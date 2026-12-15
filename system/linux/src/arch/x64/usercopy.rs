use core::arch::global_asm;

use super::FaultFrame;
use crate::types::errno::Errno;

global_asm!(
    ".pushsection .text.usercopy, \"ax\"",
    //
    // size_t usercopy(void *dst, const void *src, size_t len);
    //
    ".global usercopy",
    "usercopy:",
    "mov rcx, rdx", // rep movsb requires the length in rcx.
    // Do memory copy. This is where a page fault may occur.
    ".global usercopy_fault",
    "usercopy_fault:",
    "rep movsb",
    // The usercopy recover handler.
    ".global usercopy_recover",
    "usercopy_recover:",
    "mov rax, rcx",
    "ret",
    //
    // int trigger_read_fault(const void *addr);
    //
    ".global trigger_read_fault",
    "trigger_read_fault:",
    "xor eax, eax",
    ".global trigger_read_fault_fault",
    "trigger_read_fault_fault:",
    "mov cl, byte ptr [rdi]",
    ".global trigger_read_fault_recover",
    "trigger_read_fault_recover:",
    "ret",
    //
    // int trigger_write_fault(void *addr);
    //
    ".global trigger_write_fault",
    "trigger_write_fault:",
    "xor eax, eax",
    ".global trigger_write_fault_fault",
    "trigger_write_fault_fault:",
    "lock add byte ptr [rdi], 0",
    ".global trigger_write_fault_recover",
    "trigger_write_fault_recover:",
    "ret",
    //
    // size_t usercopy_cstr(void *dst, const void *src, size_t len);
    //
    ".global usercopy_cstr",
    "usercopy_cstr:",
    "xor eax, eax", // The default return value (success).
    ".Lusercopy_cstr_loop:",
    "cmp rax, rdx",
    "je .Lusercopy_cstr_done",
    // Do memory copy. This is where a page fault may occur.
    ".global usercopy_cstr_fault",
    "usercopy_cstr_fault:",
    "movzx ecx, byte ptr [rsi + rax]",
    // Copy the byte to the destination.
    "mov byte ptr [rdi + rax], cl",
    // Is the byte zero?
    "test cl, cl",
    "je .Lusercopy_cstr_done",  // Yes, we're done.
    "inc rax",                  // No, go to the next byte.
    "jmp .Lusercopy_cstr_loop", // Loop!
    ".Lusercopy_cstr_done:",
    // The usercopy_cstr recover handler.
    ".global usercopy_cstr_recover",
    "usercopy_cstr_recover:",
    "ret",
    ".popsection",
);

unsafe extern "C" {
    #[link_name = "usercopy"]
    fn usercopy_asm(dst: *mut u8, src: *const u8, len: usize) -> usize;
    static usercopy_fault: u8;
    static usercopy_recover: u8;

    #[link_name = "trigger_read_fault"]
    fn trigger_read_fault_asm(addr: *const u8) -> usize;
    static trigger_read_fault_fault: u8;
    static trigger_read_fault_recover: u8;

    #[link_name = "trigger_write_fault"]
    fn trigger_write_fault_asm(addr: *mut u8) -> usize;
    static trigger_write_fault_fault: u8;
    static trigger_write_fault_recover: u8;

    #[link_name = "usercopy_cstr"]
    fn usercopy_cstr_asm(dst: *mut u8, src: *const u8, len: usize) -> usize;
    static usercopy_cstr_fault: u8;
    static usercopy_cstr_recover: u8;
}

/// Copies `len` bytes from/to a user buffer.
///
/// # Safety
///
/// The system memory buffer must be valid for `len` bytes.
pub unsafe fn usercopy(dst: *mut u8, src: *const u8, len: usize) -> usize {
    let not_copied = unsafe { usercopy_asm(dst, src, len) };
    len - not_copied
}

pub fn trigger_read_fault(addr: usize) -> Result<(), Errno> {
    let failed = unsafe { trigger_read_fault_asm(addr as *const u8) };
    if failed != 0 {
        return Err(Errno::EFAULT);
    }

    Ok(())
}

pub fn trigger_write_fault(addr: usize) -> Result<(), Errno> {
    let failed = unsafe { trigger_write_fault_asm(addr as *mut u8) };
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
pub unsafe fn usercopy_cstr(dst: *mut u8, src: *const u8, len: usize) -> Result<usize, Errno> {
    let copied = unsafe { usercopy_cstr_asm(dst, src, len) };
    if copied == usize::MAX {
        return Err(Errno::EFAULT);
    }

    Ok(copied)
}

pub fn recover_from_usercopy_fault(frame: &mut FaultFrame) -> bool {
    let fault_addr = &raw const usercopy_fault as usize;
    if frame.rip != fault_addr {
        return false;
    }

    frame.rip = &raw const usercopy_recover as usize;
    true
}

/// Handles page faults that could not be resolved.
pub fn recover_from_unresolved_fault(frame: &mut FaultFrame) -> bool {
    let read_fault_addr = &raw const trigger_read_fault_fault as usize;
    if frame.rip == read_fault_addr {
        frame.rip = &raw const trigger_read_fault_recover as usize;
        frame.rax = 1;
        return true;
    }

    let write_fault_addr = &raw const trigger_write_fault_fault as usize;
    if frame.rip == write_fault_addr {
        frame.rip = &raw const trigger_write_fault_recover as usize;
        frame.rax = 1;
        return true;
    }

    let cstr_fault_addr = &raw const usercopy_cstr_fault as usize;
    if frame.rip == cstr_fault_addr {
        frame.rip = &raw const usercopy_cstr_recover as usize;
        frame.rax = usize::MAX;
        return true;
    }

    false
}
