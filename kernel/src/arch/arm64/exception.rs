//! Exception handling: system calls, page faults, and interrupts.
use core::arch::asm;
use core::arch::global_asm;
use core::fmt;
use core::mem::offset_of;

use ftl_types::error::ErrorCode;
use ftl_types::syscall::Syscall;
use ftl_types::thread::Fault;
use ftl_types::thread::PageFaultInfo;
use ftl_types::vmspace::PageAttrs;

use super::USER_ADDR_END;
use super::console::CONSOLE;
use super::get_cpuvar;
use super::gic::GIC;
use super::gic::IntId;
use super::thread::Thread;
use super::thread::return_to_user;
use super::timer::TIMER;
use super::timer::monotime_read;
use crate::address::UAddr;
use crate::cpuvar::CpuVar;
use crate::scheduler::Resched;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
enum ExceptionKind {
    Synchronous = 0,
    Irq = 1,
}

// Exception class.
const EC_UNKNOWN: u64 = 0x00;
const EC_ILLEGAL_STATE: u64 = 0x0e;
const EC_SVC64: u64 = 0x15;
const EC_SYSREG: u64 = 0x18;
const EC_SVE: u64 = 0x19;
const EC_SME: u64 = 0x1d;
const EC_INST_ABORT_LOWER: u64 = 0x20;
const EC_PC_ALIGNMENT: u64 = 0x22;
const EC_DATA_ABORT_LOWER: u64 = 0x24;
const EC_DATA_ABORT_SAME: u64 = 0x25;
const EC_SP_ALIGNMENT: u64 = 0x26;
const EC_FP_EXCEPTION: u64 = 0x2c;
const EC_BREAKPOINT_LOWER: u64 = 0x30;
const EC_SOFTWARE_STEP_LOWER: u64 = 0x32;
const EC_WATCHPOINT_LOWER: u64 = 0x34;
const EC_BRK: u64 = 0x3c;

/// The registers saved on the kernel stack when an exception occurs in EL1.
///
/// Callee-saved registers (X19-X29) are preserved by the Rust handler.
#[repr(C)]
struct KernelFrame {
    /// X0-X18.
    regs: [u64; 19],
    x30: u64,
    elr: u64,
    spsr: u64,
}

const KERNEL_FRAME_SIZE: usize = size_of::<KernelFrame>();

global_asm!(
    ".pushsection .text.vectors, \"ax\"",
    ".balign 2048",
    ".global arm64_exception_vectors",
    "arm64_exception_vectors:",

    // Current EL with SP_EL0: unused.
    ".balign 128; mov x0, #0; b {unexpected}",
    ".balign 128; mov x0, #1; b {unexpected}",
    ".balign 128; mov x0, #2; b {unexpected}",
    ".balign 128; mov x0, #3; b {unexpected}",

    // Synchronous exceptions in the kernel mode.
    ".balign 128",
    "sub sp, sp, #{kernel_frame_size}",
    "stp x0, x1, [sp, #{frame_regs_offset}]",
    "mov x0, #{kind_synchronous}",
    "b {kernel_entry}",

    // IRQ in the kernel mode.
    ".balign 128",
    "sub sp, sp, #{kernel_frame_size}",
    "stp x0, x1, [sp, #{frame_regs_offset}]",
    "mov x0, #{kind_irq}",
    "b {kernel_entry}",
    ".balign 128; mov x0, #6; b {unexpected}",
    ".balign 128; mov x0, #7; b {unexpected}",

    // Synchronous exceptions in the user mode.
    ".balign 128",
    "stp x0, x1, [sp, #-16]!",
    "mov x0, #{kind_synchronous}",
    "b {user_entry}",

    // IRQ in the user mode.
    ".balign 128",
    "stp x0, x1, [sp, #-16]!",
    "mov x0, #{kind_irq}",
    "b {user_entry}",
    ".balign 128; mov x0, #10; b {unexpected}",
    ".balign 128; mov x0, #11; b {unexpected}",

    // Lower EL using AArch32: unsupported.
    ".balign 128; mov x0, #12; b {unexpected}",
    ".balign 128; mov x0, #13; b {unexpected}",
    ".balign 128; mov x0, #14; b {unexpected}",
    ".balign 128; mov x0, #15; b {unexpected}",
    ".popsection",
    unexpected = sym handle_unexpected_exception,
    kernel_entry = sym kernel_entry,
    user_entry = sym user_entry,
    kernel_frame_size = const KERNEL_FRAME_SIZE,
    frame_regs_offset = const offset_of!(KernelFrame, regs),
    kind_synchronous = const ExceptionKind::Synchronous as usize,
    kind_irq = const ExceptionKind::Irq as usize,
);

unsafe extern "C" {
    static arm64_exception_vectors: u8;
    static usercopy0: u8;
    static usercopy0_recover: u8;
    static usercopy1: u8;
    static usercopy1_recover: u8;
}

/// The entry point in the kernel mode.
#[unsafe(naked)]
extern "C" fn kernel_entry() -> ! {
    core::arch::naked_asm!(
        // X0 = ExceptionKind
        // SP = KernelFrame, where X0 and X1 are already saved

        // Save the registers to the kernel stack.
        "stp x2, x3, [sp, #({regs_offset} + 2 * 8)]",
        "stp x4, x5, [sp, #({regs_offset} + 4 * 8)]",
        "stp x6, x7, [sp, #({regs_offset} + 6 * 8)]",
        "stp x8, x9, [sp, #({regs_offset} + 8 * 8)]",
        "stp x10, x11, [sp, #({regs_offset} + 10 * 8)]",
        "stp x12, x13, [sp, #({regs_offset} + 12 * 8)]",
        "stp x14, x15, [sp, #({regs_offset} + 14 * 8)]",
        "stp x16, x17, [sp, #({regs_offset} + 16 * 8)]",
        "str x18, [sp, #({regs_offset} + 18 * 8)]",
        "str x30, [sp, #{x30_offset}]",
        "mrs x2, elr_el1",
        "mrs x3, spsr_el1",
        "stp x2, x3, [sp, #{elr_offset}]",

        "mov x1, sp", // frame
        "bl {handle_kernel_exception}",

        // Restore the registers from the kernel stack.
        "ldp x2, x3, [sp, #{elr_offset}]",
        "msr elr_el1, x2",
        "msr spsr_el1, x3",
        "ldp x0, x1, [sp, #({regs_offset} + 0 * 8)]",
        "ldp x2, x3, [sp, #({regs_offset} + 2 * 8)]",
        "ldp x4, x5, [sp, #({regs_offset} + 4 * 8)]",
        "ldp x6, x7, [sp, #({regs_offset} + 6 * 8)]",
        "ldp x8, x9, [sp, #({regs_offset} + 8 * 8)]",
        "ldp x10, x11, [sp, #({regs_offset} + 10 * 8)]",
        "ldp x12, x13, [sp, #({regs_offset} + 12 * 8)]",
        "ldp x14, x15, [sp, #({regs_offset} + 14 * 8)]",
        "ldp x16, x17, [sp, #({regs_offset} + 16 * 8)]",
        "ldr x18, [sp, #({regs_offset} + 18 * 8)]",
        "ldr x30, [sp, #{x30_offset}]",
        "add sp, sp, #{kernel_frame_size}",
        "eret",
        handle_kernel_exception = sym handle_kernel_exception,
        regs_offset = const offset_of!(KernelFrame, regs),
        x30_offset = const offset_of!(KernelFrame, x30),
        elr_offset = const offset_of!(KernelFrame, elr),
        kernel_frame_size = const KERNEL_FRAME_SIZE,
    )
}

/// The entry point in the user mode.
#[unsafe(naked)]
extern "C" fn user_entry() -> ! {
    core::arch::naked_asm!(
        // X0 = ExceptionKind
        // SP = the top of the kernel stack, where the user's X0 and X1 are pushed

        // Save the registers to the current thread's struct.
        "mrs x1, tpidr_el1",
        "ldr x1, [x1, #{current_thread_offset}]",
        "stp x2, x3, [x1, #({regs_offset} + 2 * 8)]",
        "stp x4, x5, [x1, #({regs_offset} + 4 * 8)]",
        "stp x6, x7, [x1, #({regs_offset} + 6 * 8)]",
        "stp x8, x9, [x1, #({regs_offset} + 8 * 8)]",
        "stp x10, x11, [x1, #({regs_offset} + 10 * 8)]",
        "stp x12, x13, [x1, #({regs_offset} + 12 * 8)]",
        "stp x14, x15, [x1, #({regs_offset} + 14 * 8)]",
        "stp x16, x17, [x1, #({regs_offset} + 16 * 8)]",
        "stp x18, x19, [x1, #({regs_offset} + 18 * 8)]",
        "stp x20, x21, [x1, #({regs_offset} + 20 * 8)]",
        "stp x22, x23, [x1, #({regs_offset} + 22 * 8)]",
        "stp x24, x25, [x1, #({regs_offset} + 24 * 8)]",
        "stp x26, x27, [x1, #({regs_offset} + 26 * 8)]",
        "stp x28, x29, [x1, #({regs_offset} + 28 * 8)]",
        "str x30, [x1, #({regs_offset} + 30 * 8)]",

        // Load the user's X0 and X1 temporarily saved in the kernel stack.
        "ldp x2, x3, [sp], #16",
        // Save those registers too.
        "stp x2, x3, [x1, #({regs_offset} + 0 * 8)]",

        // Save more thread state.
        "mrs x2, sp_el0",
        "str x2, [x1, #{sp_offset}]",
        "mrs x2, elr_el1",
        "str x2, [x1, #{pc_offset}]",
        "mrs x2, spsr_el1",
        "str x2, [x1, #{pstate_offset}]",
        "mrs x2, tpidr_el0",
        "str x2, [x1, #{tpidr_offset}]",

        "b {handle_user_exception}",
        handle_user_exception = sym handle_user_exception,
        current_thread_offset = const offset_of!(CpuVar, current_thread),
        regs_offset = const offset_of!(Thread, regs),
        sp_offset = const offset_of!(Thread, sp),
        pc_offset = const offset_of!(Thread, pc),
        pstate_offset = const offset_of!(Thread, pstate),
        tpidr_offset = const offset_of!(Thread, tpidr),
    )
}

/// Reads `FAR_EL1`, which contains the page fault address.
fn read_far() -> u64 {
    let far: u64;
    unsafe {
        asm!("mrs {}, far_el1", out(reg) far);
    }
    far
}

/// `ESR_EL1` register.
#[derive(Clone, Copy)]
struct Esr(u64);

impl Esr {
    /// Reads `ESR_EL1`.
    fn read() -> Esr {
        let esr: u64;
        unsafe {
            asm!("mrs {}, esr_el1", out(reg) esr);
        }
        Esr(esr)
    }

    /// The exception class.
    fn exception_class(self) -> u64 {
        (self.0 >> 26) & 0x3f
    }

    /// Checks if the exception is a translation fault (i.e. not present).
    fn is_translation_fault(self) -> bool {
        self.0 & 0b11_1100 == 0b00_0100
    }

    /// Determines the access type.
    fn data_abort_access(self) -> PageAttrs {
        // Cache flush instructions can cause page faults, and it always
        // set WnR (Write-not-Read). Handle them as read operations.
        let is_cache_maintenance = self.0 & (1 << 8) != 0;

        let is_write = self.0 & (1 << 6) != 0;
        if is_write && !is_cache_maintenance {
            PageAttrs::WRITE
        } else {
            PageAttrs::READ
        }
    }
}

impl fmt::LowerHex for Esr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::LowerHex::fmt(&self.0, f)
    }
}

extern "C" fn handle_unexpected_exception(vector_index: usize) -> ! {
    let esr = Esr::read();
    let far = read_far();
    let elr: u64;
    unsafe {
        asm!("mrs {}, elr_el1", out(reg) elr);
    }

    panic!("unexpected exception: vector={vector_index}, esr={esr:#x}, elr={elr:#x}, far={far:#x}");
}

fn is_timer_interrupt(intid: IntId) -> bool {
    let timer = TIMER.lock();
    let Some(timer) = timer.as_ref() else {
        return false;
    };

    timer.intid() == intid
}

fn is_console_interrupt(intid: IntId) -> bool {
    let console = CONSOLE.lock();
    let Some(uart) = console.as_ref() else {
        return false;
    };

    uart.intid() == intid
}

fn acknowledge_interrupt() -> Option<IntId> {
    let gic = GIC.lock();
    let gic = gic.as_ref()?;
    gic.acknowledge()
}

fn end_of_interrupt(intid: IntId) {
    let gic = GIC.lock();
    if let Some(gic) = gic.as_ref() {
        gic.end_of_interrupt(intid);
    }
}

fn handle_irq() {
    let Some(intid) = acknowledge_interrupt() else {
        // Spurious interrupt or IPI.
        return;
    };

    let now = monotime_read();
    if is_timer_interrupt(intid) {
        super::timer::handle_interrupt(now);
        crate::driver::poll(None, now);
    } else if is_console_interrupt(intid) {
        let console = CONSOLE.lock();
        if let Some(uart) = console.as_ref() {
            uart.acknowledge_interrupt();
        }
        drop(console);

        // Do not hold CONSOLE here: this reads from it.
        crate::console::handle_interrupt();
    } else {
        match u8::try_from(intid.as_u32()) {
            Ok(irq) => crate::driver::poll(Some(irq), now),
            Err(_) => warn!("unexpected interrupt: {:?}", intid),
        }
    }

    end_of_interrupt(intid);
}

/// Checks if the kernel page fault is caused by touching a user address.
///
/// Returns the kernel PC to recover from the fault.
fn recover_from_kernel_page_fault(pc: u64) -> Option<u64> {
    let usercopy0_addr = &raw const usercopy0 as u64;
    if pc == usercopy0_addr {
        return Some(&raw const usercopy0_recover as u64);
    }

    let usercopy1_addr = &raw const usercopy1 as u64;
    if pc == usercopy1_addr {
        return Some(&raw const usercopy1_recover as u64);
    }

    None
}

fn handle_user_page_fault(far: u64, info: PageFaultInfo) -> Result<(), ErrorCode> {
    if (far as usize) >= USER_ADDR_END {
        return Err(ErrorCode::BadAccess);
    }

    let fault_addr = UAddr::new(far as usize);
    let thread = get_cpuvar().current_thread.thread();
    thread.vmspace().handle_page_fault(fault_addr, info)
}

extern "C" fn handle_kernel_exception(kind: ExceptionKind, frame: &mut KernelFrame) {
    if kind == ExceptionKind::Irq {
        handle_irq();
        return;
    }

    let esr = Esr::read();
    if esr.exception_class() == EC_DATA_ABORT_SAME {
        // Handle page faults caused by user memory copies.
        if let Some(recover_pc) = recover_from_kernel_page_fault(frame.elr) {
            let far = read_far();
            let error = if esr.is_translation_fault() {
                // The page is not present. Handle it as a user page fault,
                // and retry the usercopy if it succeeds.
                let info = PageFaultInfo::new(esr.data_abort_access());
                match handle_user_page_fault(far, info) {
                    Ok(()) => return,
                    Err(err) => err,
                }
            } else {
                ErrorCode::BadAccess
            };

            frame.elr = recover_pc;
            frame.regs[0] = error.as_usize() as u64;
            return;
        }
    }

    let far = read_far();
    panic!(
        "unhandled kernel exception: esr={esr:#x}, elr={:#x}, far={far:#x}",
        frame.elr
    );
}

/// Tries to exit the current thread.
fn try_exit_current() {
    let thread = get_cpuvar().current_thread.thread();
    if let Err(e) = thread.exit() {
        warn!("failed to terminate thread: {:?}", e);
    }
}

/// Raises a user page fault.
fn raise_user_fault(fault: Fault, addr: usize, info: usize) {
    let thread = get_cpuvar().current_thread.thread();
    let arch = unsafe { &mut *thread.arch().get() };
    if let Err(err) = arch.redirect_to_fault_handler(fault, addr, info) {
        trace!("failed to write a fault frame: {err:?}");
        try_exit_current();
    }
}

/// Handles FTL system calls.
fn handle_syscall() -> Resched {
    let nr = {
        let thread = get_cpuvar().current_thread.thread();
        let arch = unsafe { &*thread.arch().get() };
        arch.regs[8]
    };

    if nr >= Syscall::BASE {
        return crate::syscall::handle_syscall();
    }

    let thread = get_cpuvar().current_thread.thread();
    let arch = unsafe { &mut *thread.arch().get() };
    if let Err(err) = arch.redirect_to_syscall_handler() {
        trace!("failed to write a syscall frame: {err:?}");
        try_exit_current();
    }

    Resched::Runnable
}

fn handle_page_fault(esr: Esr) {
    let far = read_far();
    let access = if esr.exception_class() == EC_INST_ABORT_LOWER {
        PageAttrs::EXEC
    } else {
        esr.data_abort_access()
    };

    let info = PageFaultInfo::new(access);
    let result = if esr.is_translation_fault() {
        // Try resolving the page fault in the kernel, such as lazy page
        // allocation.
        handle_user_page_fault(far, info)
    } else {
        Err(ErrorCode::BadAccess)
    };

    if let Err(err) = result {
        let info = info.with_reason(err);
        raise_user_fault(Fault::PageFault, far as usize, info.into_raw());
    }
}

fn do_handle_user_exception(kind: ExceptionKind) -> Resched {
    if kind == ExceptionKind::Irq {
        handle_irq();
        return Resched::Runnable;
    }

    let esr = Esr::read();
    let ec = esr.exception_class();
    let fault = match ec {
        EC_SVC64 => return handle_syscall(),
        EC_INST_ABORT_LOWER | EC_DATA_ABORT_LOWER => {
            handle_page_fault(esr);
            return Resched::Runnable;
        }
        EC_UNKNOWN | EC_SYSREG | EC_SVE | EC_SME => Fault::InvalidOpcode,
        EC_BRK => Fault::Breakpoint,
        EC_BREAKPOINT_LOWER | EC_SOFTWARE_STEP_LOWER | EC_WATCHPOINT_LOWER => Fault::Debug,
        EC_PC_ALIGNMENT | EC_SP_ALIGNMENT => Fault::AlignmentCheck,
        EC_FP_EXCEPTION => Fault::FloatingPointError,
        EC_ILLEGAL_STATE => Fault::GeneralProtectionFault,
        _ => {
            trace!("unknown user exception: esr={esr:#x}");
            Fault::GeneralProtectionFault
        }
    };

    trace!("user exception: esr={esr:#x}");
    raise_user_fault(fault, 0, 0);
    Resched::Runnable
}

extern "C" fn handle_user_exception(kind: ExceptionKind) -> ! {
    // `return_to_user` won't return. To make sure all objects are dropped,
    // do not add any more logic to this function.
    let resched = do_handle_user_exception(kind);
    return_to_user(resched)
}

pub(super) fn init() {
    // Install the exception vectors.
    unsafe {
        asm!(
            "msr vbar_el1, {}",
            "isb",
            in(reg) &raw const arm64_exception_vectors,
        );
    }
}
