use alloc::sync::Arc;

use ftl::mutex::Mutex;
use ftl::poll::Poll;
use ftl::quota::Quota;
use ftl::time::MonoTime;
use ftl::time::MonoTimeExt;
use ftl::vmo::Vmo;
use ftl::vmspace::VmSpace;
use ftl_types::error::ErrorCode;
use ftl_types::time::Duration;

use crate::cookie::Cookie;
use crate::net::TcpIp;
use crate::pid_table::PIdTable;
use crate::process::PId;
use crate::process::Process;
use crate::reaper::Reaper;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::errno::Errno;
use crate::vfs::Console;
use crate::vfs::FileLike;
use crate::vfs::PathNode;
use crate::vfs::build_root_dir;

pub struct Global {
    poll: Poll,
    pub quota: Arc<Quota>,
    pub root_vmspace: VmSpace,
    pub processes: Mutex<PIdTable>,
    pub reaper: Reaper,
    network: Arc<TcpIp>,
    console: Option<Arc<Console>>,
    pub root_dir: Arc<PathNode>,
    init_exit_status: Mutex<Option<c_int>>,
}

impl Global {
    pub fn new(
        quota: Quota,
        root_vmspace: VmSpace,
        image: Vmo,
        network: Arc<TcpIp>,
        console: Option<Arc<Console>>,
        stdio: Option<(Arc<dyn FileLike>, Arc<dyn FileLike>)>,
        argv: &[&[u8]],
    ) -> Result<Arc<Self>, Errno> {
        let poll = Poll::create()?;

        network.subscribe(&poll, Cookie::Network.as_usize())?;

        if let Some(console) = &console {
            console.subscribe(&poll, Cookie::Console.as_usize())?;
        }

        let quota = Arc::new(quota);
        let root_dir = build_root_dir(quota.clone(), image, network.clone());
        let this = Arc::new(Self {
            poll,
            quota,
            root_vmspace,
            processes: Mutex::new(PIdTable::new()),
            reaper: Reaper::new()?,
            network,
            console: console.clone(),
            root_dir: PathNode::root_dir(root_dir),
            init_exit_status: Mutex::new(None),
        });

        let init_process = Process::new_init(this.clone(), console, stdio, argv)?;
        this.processes.lock().insert(PId::new(1), init_process);
        Ok(this)
    }

    pub fn network(&self) -> &Arc<TcpIp> {
        &self.network
    }

    pub fn add_thread(&self, thread: Arc<Thread>, entry: usize, sp: usize) -> Result<(), Errno> {
        self.reaper
            .start_thread(&self.poll, thread.clone(), entry, sp)?;
        Ok(())
    }

    pub fn set_init_exit_status(&self, status: c_int) {
        self.init_exit_status.lock().get_or_insert(status);
    }

    pub fn init_exit_status(&self) -> Option<c_int> {
        *self.init_exit_status.lock()
    }

    pub fn handle_events(&self) {
        let now = MonoTime::now();
        let deadline = match self.network.handle_timeouts(now) {
            Some(ack_deadline) => ack_deadline,
            None => now + Duration::from_secs(1),
        };

        let raw = match self.poll.wait_until(deadline) {
            Ok(raw) => raw,
            Err(ErrorCode::TimedOut) => return,
            Err(err) => panic!("poll wait failed: {:?}", err),
        };

        match Cookie::from_usize(raw) {
            Some(Cookie::Network) => {
                self.network.handle_rx();
                self.network
                    .subscribe(&self.poll, Cookie::Network.as_usize())
                    .expect("failed to subscribe to network events");
            }
            Some(Cookie::Console) if let Some(console) = &self.console => {
                console.handle_rx();
                console
                    .subscribe(&self.poll, Cookie::Console.as_usize())
                    .expect("failed to subscribe to console events");
            }
            Some(Cookie::Thread(id)) => self.reaper.reap_thread(id),
            _ => panic!("unexpected poll cookie: {:#x}", raw),
        }
    }
}
