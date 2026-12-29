use ftl_types::error::ErrorCode;
use ftl_types::sysinfo::CpuInfo;
use ftl_types::sysinfo::SysInfo;
use ftl_types::thread::SyscallRegs;

use crate::address::UAddr;
use crate::address::USlice;
use crate::shared_ref::SharedRef;
use crate::syscall::SyscallOutput;
use crate::thread::Thread;

pub fn sys_sysinfo_read(
    _current: &SharedRef<Thread>,
    ctx: &SyscallRegs,
) -> Result<SyscallOutput, ErrorCode> {
    let Some(kind) = SysInfo::from_usize(ctx.a0) else {
        return Err(ErrorCode::InvalidArg);
    };

    let uaddr = UAddr::new(ctx.a1);
    let len = ctx.a2;
    match kind {
        SysInfo::Cpu => {
            if len != size_of::<CpuInfo>() {
                return Err(ErrorCode::InvalidArg);
            }

            let info = crate::arch::cpu_info();
            let out = USlice::new(uaddr, len)?;
            out.write(info)?;
        }
    }

    Ok(SyscallOutput::Done(0))
}
