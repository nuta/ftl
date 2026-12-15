use core::arch::asm;

use ftl_types::error::ErrorCode;

use crate::address::UAddr;

/// Copies data from user space to kernel space.
///
/// # `#[inline(never)]`
///
/// This function must not be inlined since the page fault handler uses RIP to
/// determine faults from this function.
#[inline(never)]
pub unsafe fn usercopy_read(src: UAddr, dst: *mut u8, len: usize) -> Result<(), ErrorCode> {
    let retval: usize;
    unsafe {
        asm!(
            // RAX remains zero if rep movsb goes well. If it causes a page
            // fault, the interrupt handler jumps back to usercopy0_recover,
            // with an ErrorCode in RAX.
            "xor eax, eax",
            "stac", // Enable user page access.
            ".global usercopy0; .set usercopy0, 2f; 2:",
            "rep movsb",
            ".global usercopy0_recover; .set usercopy0_recover, 3f; 3:",
            "clac", // Disable user page access.
            inout("rsi") src.as_usize() => _,
            inout("rdi") dst => _,
            inout("rcx") len => _,
            lateout("rax") retval,
            options(nostack),
        );
    }

    if retval != 0 {
        return Err(ErrorCode::from_usize(retval));
    }

    Ok(())
}

/// Copies data from kernel space to user space.
///
/// # `#[inline(never)]`
///
/// This function must not be inlined since the page fault handler uses RIP to
/// determine faults from this function.
#[inline(never)]
pub unsafe fn usercopy_write(src: *const u8, dst: UAddr, len: usize) -> Result<usize, ErrorCode> {
    let retval: usize;
    let remaining: usize;
    unsafe {
        asm!(
            "xor eax, eax",
            "stac", // Enable user page access.
            ".global usercopy1; .set usercopy1, 2f; 2:",
            "rep movsb",
            ".global usercopy1_recover; .set usercopy1_recover, 3f; 3:",
            "clac", // Disable user page access.
            inout("rsi") src => _,
            inout("rdi") dst.as_usize() => _,
            inout("rcx") len => remaining,
            lateout("rax") retval,
            options(nostack),
        );
    }

    if retval != 0 {
        let written_len = len - remaining;
        if written_len > 0 {
            return Ok(written_len);
        }

        return Err(ErrorCode::from_usize(retval));
    }

    Ok(len)
}
