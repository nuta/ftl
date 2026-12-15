use super::SyscallResult;
use crate::thread::Thread;
use crate::types::errno::Errno;
use crate::types::sys::sysinfo::SysInfo;
use crate::user::UserPtr;

pub fn sys_sysinfo(_current: &Thread, buf: UserPtr<SysInfo>) -> Result<SyscallResult, Errno> {
    // FIXME: Return actual values.
    let info = SysInfo {
        totalram: 1024 * 1024 * 1024,
        freeram: 1024 * 1024 * 1024,
        procs: 1,
        mem_unit: 1,
        ..Default::default()
    };

    buf.write(&info)?;
    Ok(SyscallResult::Done(0))
}
