use alloc::sync::Arc;
use alloc::vec::Vec;
use core::net::Ipv4Addr;

use ftl::blk::Blk;
use ftl::mutex::Mutex;
use ftl::quota::Quota;
use ftl::vmo::Vmo;
use ftl_types::handle::HandleRight;

use crate::container::Container;
use crate::container::spec::SpecParser;
use crate::net::TcpIp;
use crate::types::c_short;
use crate::types::errno::Errno;
use crate::types::sys::poll::POLLOUT;
use crate::user::UserBuf;
use crate::vfs::Context;
use crate::vfs::Directory;
use crate::vfs::FTL_FS;
use crate::vfs::FileLike;
use crate::vfs::FileSystem;
use crate::vfs::INode;

const CHILD_IP_START: Ipv4Addr = Ipv4Addr::new(10, 77, 0, 2);
const CHILD_IP_END: Ipv4Addr = Ipv4Addr::new(10, 77, 255, 254);

struct ChildIpAllocator {
    used_ips: Mutex<Vec<Ipv4Addr>>,
}

impl ChildIpAllocator {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            used_ips: Mutex::new(Vec::new()),
        })
    }

    fn alloc(self: &Arc<Self>) -> Result<ChildIp, Errno> {
        let mut used_ips = self.used_ips.lock();
        for bits in CHILD_IP_START.to_bits()..=CHILD_IP_END.to_bits() {
            let ip = Ipv4Addr::from_bits(bits);
            if !used_ips.contains(&ip) {
                // No container is using this IP.
                used_ips.push(ip);
                return Ok(ChildIp {
                    allocator: self.clone(),
                    ip,
                });
            }
        }

        Err(Errno::EADDRNOTAVAIL)
    }

    fn free(&self, ip: Ipv4Addr) {
        self.used_ips.lock().retain(|used| *used != ip);
    }
}

struct ChildIp {
    allocator: Arc<ChildIpAllocator>,
    ip: Ipv4Addr,
}

impl ChildIp {
    fn ip(&self) -> Ipv4Addr {
        self.ip
    }
}

impl Drop for ChildIp {
    fn drop(&mut self) {
        self.allocator.free(self.ip);
    }
}

/// The global state of the container system.
struct Globals {
    quota: Arc<Quota>,
    image: Vmo,
    network: Arc<TcpIp>,
    devfs: Arc<dyn Directory>,
    child_ips: Arc<ChildIpAllocator>,
}

pub struct Fork {
    globals: Arc<Globals>,
}

impl Fork {
    pub fn new(
        quota: Arc<Quota>,
        image: Vmo,
        network: Arc<TcpIp>,
        devfs: Arc<dyn Directory>,
    ) -> Self {
        Self {
            globals: Arc::new(Globals {
                quota,
                image,
                network,
                devfs,
                child_ips: ChildIpAllocator::new(),
            }),
        }
    }
}

impl FileLike for Fork {
    fn fs(&self) -> &dyn FileSystem {
        &FTL_FS
    }

    fn open(&self, _ctx: Context<'_>) -> Result<Option<Arc<dyn FileLike>>, Errno> {
        Ok(Some(Arc::new(ForkBuilder {
            globals: self.globals.clone(),
            state: Mutex::new(State::Parse(SpecParser::new())),
        })))
    }
}

enum State {
    Parse(SpecParser),
    Running {
        _container: Container,
        _child_ip: ChildIp,
    },
    Done,
}

struct ForkBuilder {
    globals: Arc<Globals>,
    state: Mutex<State>,
}

impl ForkBuilder {
    fn lookup_blk(&self, name: &[u8]) -> Result<Blk, Errno> {
        let INode::File(file) = self.globals.devfs.lookup(name)? else {
            return Err(Errno::ENOTBLK);
        };

        let Some(blk) = file.as_blk() else {
            return Err(Errno::ENOTBLK);
        };

        let blk = blk.share(HandleRight::READ)?;
        Ok(blk)
    }
}

impl FileLike for ForkBuilder {
    fn fs(&self) -> &dyn FileSystem {
        &FTL_FS
    }

    fn write(
        &self,
        _ctx: Context<'_>,
        buf: &mut UserBuf<'_>,
        _pos: &mut usize,
        _append: bool,
        _nonblocking: bool,
    ) -> Result<usize, Errno> {
        let buf = buf.read_to_vec()?;
        let mut state = self.state.lock();
        let State::Parse(parser) = &mut *state else {
            // You can't write to a finished spec.
            return Err(Errno::EINVAL);
        };

        match parser.feed(&buf) {
            Ok(None) => Ok(buf.len()),
            Ok(Some(spec)) => {
                *state = State::Done;

                let root_blk = match &spec.root_blk {
                    Some(name) => Some(self.lookup_blk(name)?),
                    None => None,
                };

                // Start a new container.
                let child_ip = self.globals.child_ips.alloc()?;
                let container = Container::spawn(
                    &self.globals.quota,
                    &self.globals.image,
                    &self.globals.network,
                    root_blk,
                    &spec,
                    child_ip.ip(),
                )?;

                *state = State::Running {
                    _container: container,
                    _child_ip: child_ip,
                };
                Ok(buf.len())
            }
            Err(err) => {
                // An error occurred while parsing the spec.
                *state = State::Done;
                Err(err)
            }
        }
    }

    fn poll(&self) -> Result<c_short, Errno> {
        Ok(POLLOUT)
    }
}
