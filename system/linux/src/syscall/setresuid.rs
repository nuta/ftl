use super::SyscallResult;
use crate::credentials::UId;
use crate::thread::Thread;
use crate::types::errno::Errno;

pub fn sys_setresuid(
    current: &Thread,
    real: u32,
    effective: u32,
    saved: u32,
) -> Result<SyscallResult, Errno> {
    let real = UId::from_raw_optional(real);
    let effective = UId::from_raw_optional(effective);
    let saved = UId::from_raw_optional(saved);

    current
        .process()
        .update_credentials(|credentials| credentials.setresuid(real, effective, saved))?;
    Ok(SyscallResult::Done(0))
}
