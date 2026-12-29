use super::SyscallResult;
use crate::thread::Thread;
use crate::types::errno::Errno;
use crate::wait_queue::WaitSet;

pub fn sys_pause(current: &Thread) -> Result<SyscallResult, Errno> {
    let process = current.process();
    let mut wait_set = WaitSet::new(current);
    wait_set.subscribe(process.signal_wait_queue());

    while !current.is_interrupted() {
        wait_set.wait()?;
    }

    Err(Errno::EINTR)
}
