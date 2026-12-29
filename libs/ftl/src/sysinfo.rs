use core::mem::MaybeUninit;

use ftl_types::error::ErrorCode;
use ftl_types::syscall::Syscall;
pub use ftl_types::sysinfo::CpuInfo;
use ftl_types::sysinfo::SysInfo;

use crate::arch::syscall3;

pub trait SysInfoExt: Sized {
    fn read() -> Result<Self, ErrorCode>;
}

impl SysInfoExt for CpuInfo {
    fn read() -> Result<Self, ErrorCode> {
        // SAFETY: The kernel writes a CpuInfo for SysInfo::Cpu.
        unsafe { sysinfo_read(SysInfo::Cpu) }
    }
}

/// # Safety
///
/// `T` must be the struct that the kernel writes for `kind`.
unsafe fn sysinfo_read<T>(kind: SysInfo) -> Result<T, ErrorCode> {
    let mut info = MaybeUninit::<T>::uninit();
    syscall3(
        Syscall::SysInfoRead,
        kind as usize,
        info.as_mut_ptr() as usize,
        size_of::<T>(),
    )?;

    // SAFETY: The kernel filled in all bytes of `info`.
    let info = unsafe { info.assume_init() };
    Ok(info)
}
