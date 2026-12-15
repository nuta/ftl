use core::arch::asm;

use ftl_types::error::ErrorCode;
use ftl_types::syscall::Syscall;

pub fn unreachable() -> ! {
    unsafe {
        asm!("udf #0", options(noreturn));
    }
}

#[unsafe(naked)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn start() {
    core::arch::naked_asm!(
        "ldr x0, [sp]", // cmdline pointer
        "ldr x1, [sp, #8]", // cmdline len
        "bl {entry}",
        "udf #0",
        entry = sym crate::start::start_main,
    );
}

fn convert_retval(x0: usize) -> Result<usize, ErrorCode> {
    let ret = x0 as isize;
    if ret < 0 {
        Err(ErrorCode::from_usize(x0))
    } else {
        Ok(x0)
    }
}

pub fn syscall0(n: Syscall) -> Result<usize, ErrorCode> {
    let x0;
    unsafe {
        asm!("svc #0", in("x8") n.as_usize(), lateout("x0") x0);
    }
    convert_retval(x0)
}

pub fn syscall1(n: Syscall, a0: usize) -> Result<usize, ErrorCode> {
    let mut x0 = a0;
    unsafe {
        asm!("svc #0", in("x8") n.as_usize(), inlateout("x0") x0);
    }
    convert_retval(x0)
}

pub fn syscall2(n: Syscall, a0: usize, a1: usize) -> Result<usize, ErrorCode> {
    let mut x0 = a0;
    unsafe {
        asm!(
            "svc #0",
            in("x8") n.as_usize(),
            inlateout("x0") x0,
            in("x1") a1,
        );
    }
    convert_retval(x0)
}

pub fn syscall3(n: Syscall, a0: usize, a1: usize, a2: usize) -> Result<usize, ErrorCode> {
    let mut x0 = a0;
    unsafe {
        asm!(
            "svc #0",
            in("x8") n.as_usize(),
            inlateout("x0") x0,
            in("x1") a1,
            in("x2") a2,
        );
    }
    convert_retval(x0)
}

pub fn syscall4(
    n: Syscall,
    a0: usize,
    a1: usize,
    a2: usize,
    a3: usize,
) -> Result<usize, ErrorCode> {
    let mut x0 = a0;
    unsafe {
        asm!(
            "svc #0",
            in("x8") n.as_usize(),
            inlateout("x0") x0,
            in("x1") a1,
            in("x2") a2,
            in("x3") a3,
        );
    }
    convert_retval(x0)
}

pub fn syscall6(
    n: Syscall,
    a0: usize,
    a1: usize,
    a2: usize,
    a3: usize,
    a4: usize,
    a5: usize,
) -> Result<usize, ErrorCode> {
    let mut x0 = a0;
    unsafe {
        asm!(
            "svc #0",
            in("x8") n.as_usize(),
            inlateout("x0") x0,
            in("x1") a1,
            in("x2") a2,
            in("x3") a3,
            in("x4") a4,
            in("x5") a5,
        );
    }
    convert_retval(x0)
}
