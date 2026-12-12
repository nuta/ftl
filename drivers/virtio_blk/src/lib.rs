#![no_std]

use core::mem::offset_of;

use ftl_arrayvec::ArrayVec;
use ftl_driver::blk::Driver;
use ftl_driver::blk::Error;
use ftl_driver::blk::MAX_SEGMENTS;
use ftl_driver::blk::Op;
use ftl_driver::blk::Request;
use ftl_driver::device::Device;
use ftl_driver::dma::DmaBuf;
use ftl_driver::env::Env;
use ftl_driver::env::OutOfMemoryError;
use ftl_driver::trace;
use ftl_driver::warn;
use ftl_utils::spinlock::SpinLock;
use ftl_virtio::ChainEntry;
use ftl_virtio::DeviceType;
use ftl_virtio::Transport;
use ftl_virtio::VirtQueue;
use ftl_virtio::VirtioTransport;
use ftl_virtio::virtqueue::PushError;

const SECTOR_SIZE: usize = 512;
const CONFIG_CAPACITY: u16 = 0;

const VIRTIO_BLK_T_IN: u32 = 0;
const VIRTIO_BLK_T_OUT: u32 = 1;
const VIRTIO_BLK_S_OK: u8 = 0;

#[repr(C)]
struct ReqHeader {
    request_type: u32,
    reserved: u32,
    sector: u64,
}

#[repr(C)]
struct VirtioBlkReq {
    header: ReqHeader,
    status: u8,
}

#[derive(Debug)]
pub enum InitError {
    FeaturesNotAccepted(ftl_virtio::Error),
    VqSetup(ftl_virtio::Error),
    QueueTooSmall(usize),
    OutOfMemory,
    BadGeometry,
}

/// A `VirtioBlkReq` for each descriptor, indexed by the head descriptor index
/// of the chain.
struct ReqTable(DmaBuf);

impl ReqTable {
    fn new(env: &dyn Env, queue_size: usize) -> Result<Self, OutOfMemoryError> {
        let buf = env.alloc_dma(queue_size * size_of::<VirtioBlkReq>())?;
        Ok(Self(buf))
    }

    fn offset(index: u16) -> usize {
        index as usize * size_of::<VirtioBlkReq>()
    }

    fn write(&mut self, index: u16, req: VirtioBlkReq) {
        let offset = Self::offset(index);
        let bytes = &mut self.0.as_mut_slice()[offset..offset + size_of::<VirtioBlkReq>()];
        let req_ptr = bytes.as_mut_ptr() as *mut VirtioBlkReq;

        // SAFETY: `bytes` is large enough for `VirtioBlkReq`. Since DmaBuf
        // does not guarantee the alignment, `write_unaligned` is necessary.
        unsafe { req_ptr.write_unaligned(req) };
    }

    fn header_paddr(&self, index: u16) -> u64 {
        let offset = Self::offset(index) + offset_of!(VirtioBlkReq, header);
        (self.0.paddr() + offset) as u64
    }

    fn status_paddr(&self, index: u16) -> u64 {
        let offset = Self::offset(index) + offset_of!(VirtioBlkReq, status);
        (self.0.paddr() + offset) as u64
    }

    fn status(&self, index: u16) -> u8 {
        let offset = Self::offset(index) + offset_of!(VirtioBlkReq, status);
        self.0.as_slice()[offset]
    }
}

struct Inflight<T> {
    token: T,
    /// The head descriptor index of the chain.
    index: u16,
}

struct Mutable<T> {
    vq: VirtQueue<Inflight<T>>,
    req_table: ReqTable,
}

pub struct VirtioBlk<T> {
    transport: Transport,
    num_sectors: u64,
    max_inflights: usize,
    mutable: SpinLock<Mutable<T>>,
}

impl<T> VirtioBlk<T> {
    pub fn init(env: &dyn Env, transport: Transport) -> Result<Self, InitError> {
        transport.acknowledge(env);
        transport
            .write_guest_features(env, 0)
            .map_err(InitError::FeaturesNotAccepted)?;

        let mut capacity_raw = [0; 8];
        read_config(&transport, env, CONFIG_CAPACITY, &mut capacity_raw);
        let num_sectors = u64::from_le_bytes(capacity_raw);
        if num_sectors == 0 {
            return Err(InitError::BadGeometry);
        }

        trace!(env, "virtio-blk: num_sectors={}", num_sectors);

        let vq = transport
            .setup_virtqueue(env, 0)
            .map_err(InitError::VqSetup)?;

        // 2 = header + max segments + status.
        if vq.queue_size() < MAX_SEGMENTS + 2 {
            return Err(InitError::QueueTooSmall(vq.queue_size()));
        }

        // 3 = header + minimum segments + status.
        let max_inflights = vq.queue_size() / 3;

        let Ok(req_table) = ReqTable::new(env, vq.queue_size()) else {
            return Err(InitError::OutOfMemory);
        };

        transport.driver_ok(env);

        Ok(Self {
            transport,
            num_sectors,
            max_inflights,
            mutable: SpinLock::new(Mutable { vq, req_table }),
        })
    }
}

fn read_config(transport: &Transport, env: &dyn Env, offset: u16, buf: &mut [u8]) {
    for (i, byte) in buf.iter_mut().enumerate() {
        *byte = transport.read_device_config8(env, offset + i as u16);
    }
}

impl<T: Send> Driver for VirtioBlk<T> {
    type Token = T;

    fn probe(env: &dyn Env, device: &Device) -> Option<Self> {
        let transport = Transport::probe(env, device, DeviceType::Block)?;
        match Self::init(env, transport) {
            Ok(driver) => Some(driver),
            Err(err) => {
                warn!(env, "failed to initialize virtio-blk: {:?}", err);
                None
            }
        }
    }

    fn block_size(&self) -> usize {
        SECTOR_SIZE
    }

    fn num_blocks(&self) -> u64 {
        self.num_sectors
    }

    fn max_inflights(&self) -> usize {
        self.max_inflights
    }

    fn try_submit(&self, env: &dyn Env, token: T, request: &Request<'_>) -> Result<(), (T, Error)> {
        if request.segments.is_empty() || request.segments.len() > MAX_SEGMENTS {
            return Err((token, Error::InvalidRequest));
        }

        let mut mutable = self.mutable.lock();
        let Some(index) = mutable.vq.next_head_index() else {
            return Err((token, Error::Full));
        };

        let request_type = match request.op {
            Op::Read => VIRTIO_BLK_T_IN,
            Op::Write => VIRTIO_BLK_T_OUT,
        };

        let req = VirtioBlkReq {
            header: ReqHeader {
                request_type: request_type.to_le(),
                reserved: 0,
                sector: request.block.to_le(),
            },
            status: 0xff,
        };

        mutable.req_table.write(index, req);

        // Prepare a descriptor chain. Because # of segments is checked above,
        // all push() calls below should never fail.
        let mut chain: ArrayVec<ChainEntry, { MAX_SEGMENTS + 2 }> = ArrayVec::new();
        chain
            .try_push(ChainEntry::Read {
                paddr: mutable.req_table.header_paddr(index),
                len: size_of::<ReqHeader>() as u32,
            })
            .unwrap();

        // Push data descriptors.
        for segment in request.segments {
            let paddr = segment.paddr as u64;
            let len = segment.len as u32;
            let entry = match request.op {
                Op::Read => ChainEntry::Write { paddr, len },
                Op::Write => ChainEntry::Read { paddr, len },
            };

            chain.try_push(entry).unwrap();
        }

        // Push status descriptor.
        chain
            .try_push(ChainEntry::Write {
                paddr: mutable.req_table.status_paddr(index),
                len: 1,
            })
            .unwrap();

        let inflight = Inflight { token, index };
        if let Err((err, inflight)) = mutable.vq.push(chain.as_slice(), inflight) {
            match err {
                PushError::TooManyDescs => return Err((inflight.token, Error::Full)),
                PushError::ZeroDescs => {
                    warn!(env, "virtqueue push error: zero descriptors");
                    return Err((inflight.token, Error::Bug));
                }
            }
        }

        self.transport.notify(env, &mutable.vq);
        Ok(())
    }

    fn handle_interrupt(&self, env: &dyn Env) {
        self.transport.read_isr(env);
    }

    fn poll(&self, env: &dyn Env) -> Option<(T, Result<(), Error>)> {
        let mut mutable = self.mutable.lock();
        loop {
            match mutable.vq.pop() {
                Ok(Some((Inflight { token, index }, _total_len))) => {
                    let status = mutable.req_table.status(index);
                    let result = if status == VIRTIO_BLK_S_OK {
                        Ok(())
                    } else {
                        Err(Error::Io)
                    };

                    return Some((token, result));
                }
                Ok(None) => return None,
                // Ignore bad descriptors.
                Err(err) => {
                    warn!(env, "virtqueue pop error: {err:?}");
                }
            }
        }
    }
}
