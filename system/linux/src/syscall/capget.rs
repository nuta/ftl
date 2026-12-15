use super::SyscallResult;
use crate::thread::Thread;
use crate::types::errno::Errno;
use crate::types::sys::capability::CapUserData;
use crate::types::sys::capability::CapUserHeader;
use crate::types::sys::capability::LINUX_CAPABILITY_VERSION_3;
use crate::user::UserPtr;

pub fn sys_capget(
    _current: &Thread,
    header: UserPtr<CapUserHeader>,
    data: UserPtr<[CapUserData; 2]>,
) -> Result<SyscallResult, Errno> {
    let mut header_value = header.read()?;
    let version = header_value.version;

    // Write the version we support.
    header_value.version = LINUX_CAPABILITY_VERSION_3;
    header.write(&header_value)?;

    if data.is_null() {
        return Ok(SyscallResult::Done(0));
    }

    if version != LINUX_CAPABILITY_VERSION_3 {
        return Err(Errno::EINVAL);
    }

    // Tell that the process holds every capability.
    let all = CapUserData {
        effective: !0,
        permitted: !0,
        inheritable: 0,
    };

    // Write 2 structs for lower and upper 32-bit capability bits (64 bits total).
    data.write(&[all; 2])?;
    Ok(SyscallResult::Done(0))
}
