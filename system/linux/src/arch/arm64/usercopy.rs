use core::arch::asm;

use super::FaultFrame;
use crate::types::errno::Errno;

unsafe extern "C" {
    static usercopy_fault0: u8;
    static usercopy_fault1: u8;
    static usercopy_fault2: u8;
    static usercopy_fault3: u8;
    static usercopy_recover: u8;

    static trigger_read_fault_fault0: u8;
    static trigger_read_fault_recover: u8;

    static trigger_write_fault_fault0: u8;
    static trigger_write_fault_fault1: u8;
    static trigger_write_fault_recover: u8;

    static usercopy_cstr_fault0: u8;
    static usercopy_cstr_recover: u8;
}

/// Copies `len` bytes from/to a user buffer.
///
/// # Safety
///
/// The system memory buffer must be valid for `len` bytes.
///
/// # `#[inline(never)]`
///
/// This function must not be inlined since the exception handler uses PC to
/// determine faults from this function.
#[inline(never)]
pub unsafe fn usercopy(dst: *mut u8, src: *const u8, len: usize) -> usize {
    let not_copied: usize;
    unsafe {
        asm!(
            // If dst or src is not 8-byte aligned, copy byte by byte.
            "orr {tmp}, {dst}, {src}",
            "tst {tmp}, #0b111",
            "b.ne 5f",

            // Label 2: Check if we can copy 8 bytes at once.
            "2:",
            "cmp {len}, #8", // If len < 8, jump to label 5.
            "b.lo 5f",

            // Label 3: Read 8 bytes from src.
            ".global usercopy_fault0; .set usercopy_fault0, 3f; 3:",
            "ldr {tmp}, [{src}], #8",

            // Label 4: Write the 8 bytes to dst.
            ".global usercopy_fault1; .set usercopy_fault1, 4f; 4:",
            "str {tmp}, [{dst}], #8",

            // Repeat while len > 8.
            "sub {len}, {len}, #8",
            "b 2b",

            // Label 5: If len == 0, we're done.
            "5:",
            "cbz {len}, 8f",

            // Label 6: Read a byte from src.
            ".global usercopy_fault2; .set usercopy_fault2, 6f; 6:",
            "ldrb {tmp:w}, [{src}], #1",

            // Label 7: Write the byte to dst.
            ".global usercopy_fault3; .set usercopy_fault3, 7f; 7:",
            "strb {tmp:w}, [{dst}], #1",

            // Repeat while len > 0.
            "sub {len}, {len}, #1",
            "b 5b",

            // Label 8: If a load/store above causes a page fault, the exception
            // handler jumps back to this label.
            ".global usercopy_recover; .set usercopy_recover, 8f; 8:",
            dst = inout(reg) dst => _,
            src = inout(reg) src => _,
            len = inout(reg) len => not_copied,
            tmp = out(reg) _,
            options(nostack),
        );
    }

    len - not_copied
}

/// Triggers a page fault by reading a byte from the user address.
///
/// # `#[inline(never)]`
///
/// This function must not be inlined since the exception handler uses PC to
/// determine faults from this function.
#[inline(never)]
pub fn trigger_read_fault(addr: usize) -> Result<(), Errno> {
    let failed: usize;
    unsafe {
        asm!(
            // Read a byte from addr with EL0 permissions.
            ".global trigger_read_fault_fault0; .set trigger_read_fault_fault0, 2f; 2:",
            "ldrb {tmp:w}, [{addr}]",

            // If ldrb causes a page fault, the exception handler jumps back
            // to this label with x0 = 1.
            ".global trigger_read_fault_recover; .set trigger_read_fault_recover, 3f; 3:",
            addr = in(reg) addr,
            tmp = out(reg) _,
            inout("x0") 0usize => failed,
            options(nostack),
        );
    }

    if failed != 0 {
        return Err(Errno::EFAULT);
    }

    Ok(())
}

/// Triggers a page fault by writing a byte to the user address.
///
/// # `#[inline(never)]`
///
/// This function must not be inlined since the exception handler uses PC to
/// determine faults from this function.
#[inline(never)]
pub fn trigger_write_fault(addr: usize) -> Result<(), Errno> {
    let failed: usize;
    unsafe {
        asm!(
            // Read the current value (load-exclusive).
            "2:",
            ".global trigger_write_fault_fault0; .set trigger_write_fault_fault0, 3f; 3:",
            "ldxrb {tmp:w}, [{addr}]",

            // Write the same value (store-exclusive). This fails if another
            // CPU has just written to his address.
            ".global trigger_write_fault_fault1; .set trigger_write_fault_fault1, 4f; 4:",
            "stxrb {status:w}, {tmp:w}, [{addr}]",

            // Retry if someone else wrote to it in between.
            "cbnz {status:w}, 2b",

            // If ldxrb/stxrb causes a page fault, the exception handler jumps
            // back to this label with x0 = 1.
            ".global trigger_write_fault_recover; .set trigger_write_fault_recover, 5f; 5:",
            addr = in(reg) addr,
            tmp = out(reg) _,
            status = out(reg) _,
            inout("x0") 0usize => failed,
            options(nostack),
        );
    }

    if failed != 0 {
        return Err(Errno::EFAULT);
    }

    Ok(())
}

/// Copies a NUL-terminated string from/to a user buffer, up to `len` bytes
/// (excluding the NUL terminator).
///
/// # Safety
///
/// The system memory buffer must be valid for `len` bytes.
///
/// # `#[inline(never)]`
///
/// This function must not be inlined since the exception handler uses PC to
/// determine faults from this function.
#[inline(never)]
pub unsafe fn usercopy_cstr(dst: *mut u8, src: *const u8, len: usize) -> Result<usize, Errno> {
    let copied: usize;
    unsafe {
        asm!(
            // Label 2: If x0 == len, we're done.
            "2:",
            "cmp x0, {len}",
            "b.eq 4f",

            // Label 3: Read a byte from src.
            ".global usercopy_cstr_fault0; .set usercopy_cstr_fault0, 3f; 3:",
            "ldrb {tmp:w}, [{src}, x0]",

            // Write the byte to dst.
            "strb {tmp:w}, [{dst}, x0]",

            // If it's the NUL terminator, we're done.
            "cbz {tmp:w}, 4f",

            // Repeat with the next byte.
            "add x0, x0, #1",
            "b 2b",

            // If ldrb causes a page fault, the exception handler jumps back
            // to this label with x0 = usize::MAX.
            ".global usercopy_cstr_recover; .set usercopy_cstr_recover, 4f; 4:",
            dst = in(reg) dst,
            src = in(reg) src,
            len = in(reg) len,
            tmp = out(reg) _,
            inout("x0") 0usize => copied,
            options(nostack),
        );
    }

    if copied == usize::MAX {
        return Err(Errno::EFAULT);
    }

    Ok(copied)
}

fn is_usercopy_fault(pc: usize) -> bool {
    let fault_addrs = [
        &raw const usercopy_fault0 as usize,
        &raw const usercopy_fault1 as usize,
        &raw const usercopy_fault2 as usize,
        &raw const usercopy_fault3 as usize,
    ];

    for addr in fault_addrs {
        if pc == addr {
            return true;
        }
    }

    false
}

pub fn recover_from_usercopy_fault(frame: &mut FaultFrame) -> bool {
    if !is_usercopy_fault(frame.pc) {
        return false;
    }

    frame.pc = &raw const usercopy_recover as usize;
    true
}

pub fn recover_from_unresolved_fault(frame: &mut FaultFrame) -> bool {
    let read_fault0_addr = &raw const trigger_read_fault_fault0 as usize;
    if frame.pc == read_fault0_addr {
        frame.pc = &raw const trigger_read_fault_recover as usize;
        frame.regs[0] = 1; // x0
        return true;
    }

    let write_fault0_addr = &raw const trigger_write_fault_fault0 as usize;
    let write_fault1_addr = &raw const trigger_write_fault_fault1 as usize;
    if frame.pc == write_fault0_addr || frame.pc == write_fault1_addr {
        frame.pc = &raw const trigger_write_fault_recover as usize;
        frame.regs[0] = 1; // x0
        return true;
    }

    let cstr_fault0_addr = &raw const usercopy_cstr_fault0 as usize;
    if frame.pc == cstr_fault0_addr {
        frame.pc = &raw const usercopy_cstr_recover as usize;
        frame.regs[0] = usize::MAX; // x0
        return true;
    }

    false
}
