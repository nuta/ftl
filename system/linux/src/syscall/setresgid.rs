use super::SyscallResult;
use crate::credentials::GId;
use crate::thread::Thread;
use crate::types::errno::Errno;

pub fn sys_setresgid(
    current: &Thread,
    real: u32,
    effective: u32,
    saved: u32,
) -> Result<SyscallResult, Errno> {
    let real = GId::from_raw_optional(real);
    let effective = GId::from_raw_optional(effective);
    let saved = GId::from_raw_optional(saved);

    current
        .process()
        .update_credentials(|credentials| credentials.setresgid(real, effective, saved))?;
    Ok(SyscallResult::Done(0))
}
