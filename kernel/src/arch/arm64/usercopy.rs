use core::arch::asm;

use ftl_types::error::ErrorCode;

use crate::address::UAddr;

/// Copies data from user space to kernel space.
///
/// # `#[inline(never)]`
///
/// This function must not be inlined since the exception handler uses PC to
/// determine faults from this function.
#[inline(never)]
pub unsafe fn usercopy_read(src: UAddr, dst: *mut u8, len: usize) -> Result<(), ErrorCode> {
    let retval: usize;
    unsafe {
        asm!(
            // if len == 0, jump to 3f.
            "cbz {len}, 3f",
            
            // Read a byte from a user address, with EL0 permissions.
            ".global usercopy0; .set usercopy0, 2f; 2:",
            "ldtrb {tmp:w}, [{src}]",
            "add {src}, {src}, #1",

            // Write it to kernel space.
            "strb {tmp:w}, [{dst}], #1",

            // Repeat until len reaches zero.
            "subs {len}, {len}, #1",
            "b.ne 2b",

            // If ldtrb causes a page fault, the exception handler jumps back
            // to this label.
            ".global usercopy0_recover; .set usercopy0_recover, 3f; 3:",
            src = inout(reg) src.as_usize() => _,
            dst = inout(reg) dst => _,
            len = inout(reg) len => _,
            tmp = out(reg) _,
            inout("x0") 0usize => retval,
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
/// This function must not be inlined since the exception handler uses PC to
/// determine faults from this function.
#[inline(never)]
pub unsafe fn usercopy_write(src: *const u8, dst: UAddr, len: usize) -> Result<usize, ErrorCode> {
    let retval: usize;
    let remaining: usize;
    unsafe {
        asm!(
            // If len == 0, jump to 3f.
            "cbz {len}, 3f",

            // Read a byte from kernel space.
            "2:",
            "ldrb {tmp:w}, [{src}], #1",

            // Write it to user space, with EL0 permissions.
            ".global usercopy1; .set usercopy1, 4f; 4:",
            "sttrb {tmp:w}, [{dst}]",
            "add {dst}, {dst}, #1",

            // Repeat until len reaches zero.
            "subs {len}, {len}, #1",
            "b.ne 2b",

            // If sttrb causes a page fault, the exception handler jumps back
            // to this label.
            ".global usercopy1_recover; .set usercopy1_recover, 3f; 3:",
            src = inout(reg) src => _,
            dst = inout(reg) dst.as_usize() => _,
            len = inout(reg) len => remaining,
            tmp = out(reg) _,
            inout("x0") 0usize => retval,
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
