#![no_std]

mod scsi;

use core::mem::MaybeUninit;
use core::mem::offset_of;

use ftl_arrayvec::ArrayVec;
use ftl_driver::blk::Driver;
use ftl_driver::blk::Error;
use ftl_driver::blk::MAX_SEGMENTS;
use ftl_driver::blk::Op;
use ftl_driver::blk::Request;
use ftl_driver::blk::Segment;
use ftl_driver::device::Device;
use ftl_driver::dma::DmaBuf;
use ftl_driver::env::Env;
use ftl_driver::env::OutOfMemoryError;
use ftl_driver::error;
use ftl_driver::info;
use ftl_driver::trace;
use ftl_driver::warn;
use ftl_utils::spinlock::SpinLock;
use ftl_virtio::ChainEntry;
use ftl_virtio::DeviceType;
use ftl_virtio::Transport;
use ftl_virtio::VirtQueue;
use ftl_virtio::VirtioTransport;
use ftl_virtio::virtqueue::PushError;

use crate::scsi::CDB_LEN;
use crate::scsi::Cdb;
use crate::scsi::DeviceType;
use crate::scsi::InquiryData;
use crate::scsi::Qualifier;
use crate::scsi::ReadCapacity16Data;
use crate::scsi::STATUS_CHECK_CONDITION;
use crate::scsi::STATUS_GOOD;
use crate::scsi::Target;

const CONFIG_NUM_QUEUES: u16 = 0;
const CONFIG_SEG_MAX: u16 = 4;
const CONFIG_SENSE_SIZE: u16 = 20;
const CONFIG_CDB_SIZE: u16 = 24;
const CONFIG_MAX_TARGET: u16 = 30;

const CONTROL_QUEUE: u16 = 0;
const EVENT_QUEUE: u16 = 1;
const REQUEST_QUEUE: u16 = 2;

const RESPONSE_OK: u8 = 0;
const MAX_CDB_SIZE: usize = 32;
const MAX_SENSE_SIZE: usize = 96;

/// The flat space LUN addressing.
const LUN_FLAT_SPACE: u16 = 0x4000;

/// The request part of the `virtio_scsi_req_cmd` struct.
#[repr(C, packed)]
struct VirtioCmdReq {
    header: u8,
    target: u8,
    lun: u16,
    reserved: [u8; 4],
    id: u64,
    task_attr: u8,
    prio: u8,
    crn: u8,
    cdb: Cdb,
    cdb_padding: [u8; MAX_CDB_SIZE - CDB_LEN],
}

impl VirtioCmdReq {
    fn new(target: Target, id: u16, cdb: Cdb) -> Self {
        Self {
            header: 1,
            target: target.0,
            lun: LUN_FLAT_SPACE.to_be(),
            reserved: [0; 4],
            id: (id as u64).to_le(),
            task_attr: 0,
            prio: 0,
            crn: 0,
            cdb,
            cdb_padding: [0; MAX_CDB_SIZE - CDB_LEN],
        }
    }
}

/// The response part of the `virtio_scsi_req_cmd` struct.
#[repr(C, packed)]
struct VirtioCmdResp {
    sense_len: u32,
    residual: u32,
    status_qualifier: u16,
    status: u8,
    response: u8,
    sense: [u8; MAX_SENSE_SIZE],
}

#[repr(C)]
struct VirtioScsiReq {
    cmd: VirtioCmdReq,
    resp: VirtioCmdResp,
}

#[derive(Debug)]
pub enum ScsiError {
    FeaturesNotAccepted(ftl_virtio::Error),
    VqSetup(ftl_virtio::Error),
    QueueTooSmall(usize),
    OutOfMemory,
    BadConfig,
    NoDisk,
    Timeout,
    Submit(Error),
    CommandFailed { response: u8, status: u8 },
    NotConnected,
    UnsupportedDeviceType(DeviceType),
}

struct Inflight<T> {
    token: Option<T>,
    index: u16,
}

struct ReqTable(DmaBuf);

impl ReqTable {
    fn new(env: &dyn Env, queue_size: usize) -> Result<Self, OutOfMemoryError> {
        let buf = env.alloc_dma(queue_size * size_of::<VirtioScsiReq>())?;
        Ok(Self(buf))
    }

    fn offset(index: u16) -> usize {
        index as usize * size_of::<VirtioScsiReq>()
    }

    fn paddr(&self, index: u16, field_offset: usize) -> u64 {
        (self.0.paddr() + Self::offset(index) + field_offset) as u64
    }

    fn write(&mut self, index: u16, cmd: VirtioCmdReq) {
        let offset = Self::offset(index) + offset_of!(VirtioScsiReq, cmd);
        let bytes = &mut self.0.as_mut_slice()[offset..offset + size_of::<VirtioCmdReq>()];
        let cmd_ptr = bytes.as_mut_ptr() as *mut VirtioCmdReq;

        // SAFETY: `bytes` is large enough for `CmdReq`, which is packed.
        unsafe { cmd_ptr.write(cmd) };
    }

    fn result(&self, index: u16) -> Result<(), ScsiError> {
        let offset = Self::offset(index) + offset_of!(VirtioScsiReq, resp);
        let bytes = self.0.as_slice();
        let response = bytes[offset + offset_of!(VirtioCmdResp, response)];
        let status = bytes[offset + offset_of!(VirtioCmdResp, status)];
        if response != RESPONSE_OK || status != STATUS_GOOD {
            return Err(ScsiError::CommandFailed { response, status });
        }

        Ok(())
    }
}

struct TargetInfo {
    block_size: usize,
    num_blocks: u64,
}

struct Mutable<T> {
    vq: VirtQueue<Inflight<T>>,
    req_table: ReqTable,
}

pub struct VirtioScsi<T> {
    transport: Transport,
    target: Target,
    block_size: usize,
    num_blocks: u64,
    seg_max: usize,
    cmd_len: usize,
    resp_len: usize,
    max_inflights: usize,
    _control_vq: VirtQueue<()>,
    _event_vq: VirtQueue<()>,
    mutable: SpinLock<Mutable<T>>,
}

impl<T> VirtioScsi<T> {
    pub fn init(env: &dyn Env, transport: Transport) -> Result<Self, ScsiError> {
        transport.acknowledge(env);
        transport
            .write_guest_features(env, 0)
            .map_err(ScsiError::FeaturesNotAccepted)?;

        let num_queues = u32::from_le_bytes(transport.read_device_config(env, CONFIG_NUM_QUEUES));
        let seg_max =
            u32::from_le_bytes(transport.read_device_config(env, CONFIG_SEG_MAX)) as usize;
        let sense_size = u32::from_le_bytes(transport.read_device_config(env, CONFIG_SENSE_SIZE));
        let cdb_size = u32::from_le_bytes(transport.read_device_config(env, CONFIG_CDB_SIZE));
        let max_target = u16::from_le_bytes(transport.read_device_config(env, CONFIG_MAX_TARGET));
        let sense_size = sense_size as usize;
        let cdb_size = cdb_size as usize;

        if num_queues == 0 {
            return Err(ScsiError::BadConfig);
        }

        if !(CDB_LEN..=MAX_CDB_SIZE).contains(&cdb_size) {
            return Err(ScsiError::BadConfig);
        }

        if sense_size > MAX_SENSE_SIZE {
            return Err(ScsiError::BadConfig);
        }

        let control_vq = transport
            .setup_virtqueue(env, CONTROL_QUEUE)
            .map_err(ScsiError::VqSetup)?;
        let event_vq = transport
            .setup_virtqueue(env, EVENT_QUEUE)
            .map_err(ScsiError::VqSetup)?;
        let vq = transport
            .setup_virtqueue(env, REQUEST_QUEUE)
            .map_err(ScsiError::VqSetup)?;

        if vq.queue_size() < MAX_SEGMENTS + 2 {
            return Err(ScsiError::QueueTooSmall(vq.queue_size()));
        }

        let Ok(req_table) = ReqTable::new(env, vq.queue_size()) else {
            return Err(ScsiError::OutOfMemory);
        };

        transport.driver_ok(env);

        let mut driver = Self {
            transport,
            target: Target(0),
            block_size: 0,
            num_blocks: 0,
            seg_max: if seg_max == 0 {
                MAX_SEGMENTS
            } else {
                seg_max.min(MAX_SEGMENTS)
            },
            cmd_len: offset_of!(VirtioCmdReq, cdb) + cdb_size,
            resp_len: offset_of!(VirtioCmdResp, sense) + sense_size,
            max_inflights: vq.queue_size() / 3,
            _control_vq: control_vq,
            _event_vq: event_vq,
            mutable: SpinLock::new(Mutable { vq, req_table }),
        };

        // FIXME: Support multiple targets.
        let last_target = u8::try_from(max_target).unwrap_or(u8::MAX);
        for id in 0..=last_target {
            let target = Target(id);
            let info = match driver.probe_target(env, target) {
                Ok(info) => info,
                Err(ScsiError::Timeout) => {
                    // The probe has timed out. We can't continue because
                    // targets share the same virtqueue and wait_command
                    // does not distinguish responses.
                    warn!(env, "target {id} timed out");
                    return Err(ScsiError::Timeout);
                }
                Err(err) => {
                    trace!(env, "target {id} is not usable: {err:?}");
                    continue;
                }
            };

            info!(
                env,
                "virtio-scsi: target {} ({} blocks, {} bytes/block)",
                target.0,
                info.num_blocks,
                info.block_size
            );

            driver.target = target;
            driver.block_size = info.block_size;
            driver.num_blocks = info.num_blocks;
            return Ok(driver);
        }

        Err(ScsiError::NoDisk)
    }

    fn probe_target(&self, env: &dyn Env, target: Target) -> Result<TargetInfo, ScsiError> {
        // Is the target connected?
        let inquiry: InquiryData = self.run_command_sync(env, target, Cdb::inquiry())?;
        if inquiry.qualifier() != Qualifier::Connected {
            return Err(ScsiError::NotConnected);
        }

        // Is the device type supported?
        match inquiry.device_type() {
            DeviceType::DirectAccess => {}
            device_type => {
                return Err(ScsiError::UnsupportedDeviceType(device_type));
            }
        };

        // Read the block size and number of blocks.
        let data: ReadCapacity16Data = self.run_command_sync(env, target, Cdb::read_capacity())?;
        let block_size = data.block_size();
        if !block_size.is_power_of_two() {
            return Err(ScsiError::BadConfig);
        }

        Ok(TargetInfo {
            block_size,
            num_blocks: data.num_blocks(),
        })
    }

    /// Execute a query command and return the result in a busy-wait loop.
    ///
    /// Use this only for the init-time probing.
    fn run_command_sync<D>(&self, env: &dyn Env, target: Target, cdb: Cdb) -> Result<D, ScsiError> {
        let len = size_of::<D>();
        let Ok(buf) = env.alloc_dma(len) else {
            return Err(ScsiError::OutOfMemory);
        };

        let segments = [Segment {
            paddr: buf.paddr(),
            len,
        }];

        // virtio-scsi raises UNIT ATTENTION after the reset. Retry the command
        // a few times.
        let mut result = Err(ScsiError::Timeout);
        for _ in 0..4 {
            if let Err((_, err)) = self.do_submit(env, None, target, cdb, Op::Read, &segments) {
                return Err(ScsiError::Submit(err));
            }

            result = self.wait_command(env);
            if let Err(ScsiError::CommandFailed { status, .. }) = result {
                if status == STATUS_CHECK_CONDITION {
                    continue;
                }
            }

            break;
        }

        if let Err(err) = result {
            // Do not free DMA buffer on timeout since we're not sure if the
            // device is still processing the command and write the response
            // back to it.
            if !matches!(err, ScsiError::Timeout) {
                env.free_dma(buf);
            }

            return Err(err);
        }

        // Prepare a buffer on the stack for the result.
        let mut data = MaybeUninit::<D>::uninit();
        let bytes = &buf.as_slice()[..len];

        // SAFETY: `bytes` is `len` long and does not overlap `data`.
        unsafe {
            core::ptr::copy_nonoverlapping(bytes.as_ptr(), data.as_mut_ptr() as *mut u8, len);
        }

        env.free_dma(buf);

        // SAFETY: All bytes are copied from the DMA buffer.
        Ok(unsafe { data.assume_init() })
    }

    /// Wait for a command to complete.
    fn wait_command(&self, env: &dyn Env) -> Result<(), ScsiError> {
        // FIXME:
        for _ in 0..0x10000 {
            if let Some((_, result)) = self.pop(env) {
                return result;
            }

            core::hint::spin_loop();
        }

        Err(ScsiError::Timeout)
    }

    /// Submit an I/O request to the device.
    fn do_submit(
        &self,
        env: &dyn Env,
        token: Option<T>,
        target: Target,
        cdb: Cdb,
        op: Op,
        segments: &[Segment],
    ) -> Result<(), (Option<T>, Error)> {
        if segments.is_empty() || segments.len() > self.seg_max {
            return Err((token, Error::InvalidRequest));
        }

        let mut mutable = self.mutable.lock();

        // Get the head index of a descriptor chain we will use.
        let Some(index) = mutable.vq.next_head_index() else {
            return Err((token, Error::Full));
        };

        // Write the command.
        mutable
            .req_table
            .write(index, VirtioCmdReq::new(target, index, cdb));

        let cmd_paddr = mutable
            .req_table
            .paddr(index, offset_of!(VirtioScsiReq, cmd));
        let resp_paddr = mutable
            .req_table
            .paddr(index, offset_of!(VirtioScsiReq, resp));

        // Add the command to the descriptor chain.
        let mut chain: ArrayVec<ChainEntry, { MAX_SEGMENTS + 2 }> = ArrayVec::new();
        if chain
            .try_push(ChainEntry::Read {
                paddr: cmd_paddr,
                len: self.cmd_len as u32,
            })
            .is_err()
        {
            return Err((token, Error::Bug));
        }

        let resp_len = self.resp_len as u32;
        if op == Op::Read {
            // Prepend the response buffer, before the data segments.
            let entry = ChainEntry::Write {
                paddr: resp_paddr,
                len: resp_len,
            };
            if chain.try_push(entry).is_err() {
                return Err((token, Error::Bug));
            }
        }

        // Add the data segments.
        for segment in segments {
            let paddr = segment.paddr as u64;
            let len = segment.len as u32;
            let entry = match op {
                Op::Read => ChainEntry::Write { paddr, len },
                Op::Write => ChainEntry::Read { paddr, len },
            };

            if chain.try_push(entry).is_err() {
                return Err((token, Error::Bug));
            }
        }

        if op == Op::Write {
            // Append the response buffer, after the data segments. Virtio
            // requires to separate device-readable/writable parts in the
            // descriptor chain.
            let entry = ChainEntry::Write {
                paddr: resp_paddr,
                len: resp_len,
            };
            if chain.try_push(entry).is_err() {
                return Err((token, Error::Bug));
            }
        }

        // Push the descriptor chain to the virtqueue.
        let inflight = Inflight { token, index };
        if let Err((err, inflight)) = mutable.vq.push(chain.as_slice(), inflight) {
            match err {
                PushError::TooManyDescs => return Err((inflight.token, Error::Full)),
                PushError::ZeroDescs => return Err((inflight.token, Error::Bug)),
            }
        }

        // Notify the device.
        self.transport.notify(env, &mutable.vq);
        Ok(())
    }

    fn pop(&self, env: &dyn Env) -> Option<(Option<T>, Result<(), ScsiError>)> {
        let mut mutable = self.mutable.lock();
        loop {
            match mutable.vq.pop() {
                Ok(Some((Inflight { token, index }, _total_len))) => {
                    return Some((token, mutable.req_table.result(index)));
                }
                Ok(None) => return None,
                Err(err) => warn!(env, "virtqueue pop error: {err:?}"),
            }
        }
    }
}

impl<T: Send> Driver for VirtioScsi<T> {
    type Token = T;

    fn probe(env: &dyn Env, device: &Device) -> Option<Self> {
        let transport = Transport::probe(env, device, DeviceType::Scsi)?;
        match Self::init(env, transport) {
            Ok(driver) => Some(driver),
            Err(err) => {
                warn!(env, "failed to initialize virtio-scsi: {:?}", err);
                None
            }
        }
    }

    fn block_size(&self) -> usize {
        self.block_size
    }

    fn num_blocks(&self) -> u64 {
        self.num_blocks
    }

    fn max_inflights(&self) -> usize {
        self.max_inflights
    }

    fn try_submit(&self, env: &dyn Env, token: T, request: &Request<'_>) -> Result<(), (T, Error)> {
        let mut len: usize = 0;
        for segment in request.segments {
            len = len.saturating_add(segment.len);
        }

        let blocks = len / self.block_size;
        if blocks == 0 || !len.is_multiple_of(self.block_size) {
            return Err((token, Error::InvalidRequest));
        }

        let Ok(blocks) = u32::try_from(blocks) else {
            return Err((token, Error::InvalidRequest));
        };

        let cdb = match request.op {
            Op::Read => Cdb::read16(request.block, blocks),
            Op::Write => Cdb::write16(request.block, blocks),
        };

        let result = self.do_submit(
            env,
            Some(token),
            self.target,
            cdb,
            request.op,
            request.segments,
        );

        match result {
            Ok(()) => Ok(()),
            Err((Some(token), err)) => Err((token, err)),
            Err((None, err)) => {
                // FIXME: Remove run_command_sync() and guarantee that the
                // token always exists.
                error!(env, "no token found for an failed submit: {err:?}");
                Ok(())
            }
        }
    }

    fn handle_interrupt(&self, env: &dyn Env) {
        self.transport.read_isr(env);
    }

    fn poll(&self, env: &dyn Env) -> Option<(T, Result<(), Error>)> {
        let (token, result) = self.pop(env)?;
        let result = match result {
            Ok(()) => Ok(()),
            Err(_) => Err(Error::Io),
        };

        // The token is None if it is a request for the init-time probing.
        let token = token?;

        Some((token, result))
    }
}
