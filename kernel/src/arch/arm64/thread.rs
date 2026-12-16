use core::arch::asm;
use core::cell::UnsafeCell;
use core::convert::Infallible;
use core::mem::MaybeUninit;
use core::mem::offset_of;

use ftl_types::error::ErrorCode;
use ftl_types::thread::FaultFrame;
use ftl_types::thread::Regs;
use ftl_types::thread::RegsKind;
use ftl_types::thread::SyscallFrame;
use ftl_types::thread::SyscallRegs;
use ftl_utils::alignment::is_aligned;

use crate::address::UAddr;
use crate::address::USlice;
use crate::arch::USER_ADDR_END;
use crate::scheduler;
use crate::scheduler::Dispatch;
use crate::scheduler::Resched;

/// EL0t (M = 0b0000), interrupts unmasked.
const USER_PSTATE: usize = 0;

/// PSTATE flags that the user mode may change: condition flags only.
const USER_PSTATE_MASK: usize = 0xf000_0000;

#[derive(Debug)]
#[repr(C)]
pub struct Thread {
    /// X0-X30. The order is important for inline assembly!
    pub(super) regs: [usize; 31],
    pub(super) sp: usize,
    pub(super) pc: usize,
    pub(super) pstate: usize,
    pub(super) tpidr: usize,
    pub(super) syscall_pc: usize,
    pub(super) fault_pc: usize,
    pub(super) syscall_frame: UAddr,
    pub(super) fault_frame: UAddr,
    fp: UnsafeCell<FpState>,
}

#[derive(Debug, Clone, Copy)]
#[repr(C, align(16))]
struct FpState {
    /// Q0-Q31. The order is important for inline assembly!
    regs: [u128; 32],
    fpcr: u64,
    fpsr: u64,
}

/// Saves the FP/SIMD registers.
fn save_fp_state(fp: *mut FpState) {
    unsafe {
        asm!(
            ".arch_extension fp",
            ".arch_extension simd",
            "stp q0, q1, [{fp}, #0]",
            "stp q2, q3, [{fp}, #32]",
            "stp q4, q5, [{fp}, #64]",
            "stp q6, q7, [{fp}, #96]",
            "stp q8, q9, [{fp}, #128]",
            "stp q10, q11, [{fp}, #160]",
            "stp q12, q13, [{fp}, #192]",
            "stp q14, q15, [{fp}, #224]",
            "stp q16, q17, [{fp}, #256]",
            "stp q18, q19, [{fp}, #288]",
            "stp q20, q21, [{fp}, #320]",
            "stp q22, q23, [{fp}, #352]",
            "stp q24, q25, [{fp}, #384]",
            "stp q26, q27, [{fp}, #416]",
            "stp q28, q29, [{fp}, #448]",
            "stp q30, q31, [{fp}, #480]",
            "mrs {tmp}, fpcr",
            "str {tmp}, [{fp}, #{fpcr_offset}]",
            "mrs {tmp}, fpsr",
            "str {tmp}, [{fp}, #{fpsr_offset}]",
            fp = in(reg) fp,
            tmp = out(reg) _,
            fpcr_offset = const offset_of!(FpState, fpcr),
            fpsr_offset = const offset_of!(FpState, fpsr),
            options(nostack),
        );
    }
}

/// Loads the FP/SIMD registers.
fn restore_fp_state(fp: *const FpState) {
    unsafe {
        asm!(
            ".arch_extension fp",
            ".arch_extension simd",
            "ldp q0, q1, [{fp}, #0]",
            "ldp q2, q3, [{fp}, #32]",
            "ldp q4, q5, [{fp}, #64]",
            "ldp q6, q7, [{fp}, #96]",
            "ldp q8, q9, [{fp}, #128]",
            "ldp q10, q11, [{fp}, #160]",
            "ldp q12, q13, [{fp}, #192]",
            "ldp q14, q15, [{fp}, #224]",
            "ldp q16, q17, [{fp}, #256]",
            "ldp q18, q19, [{fp}, #288]",
            "ldp q20, q21, [{fp}, #320]",
            "ldp q22, q23, [{fp}, #352]",
            "ldp q24, q25, [{fp}, #384]",
            "ldp q26, q27, [{fp}, #416]",
            "ldp q28, q29, [{fp}, #448]",
            "ldp q30, q31, [{fp}, #480]",
            "ldr {tmp}, [{fp}, #{fpcr_offset}]",
            "msr fpcr, {tmp}",
            "ldr {tmp}, [{fp}, #{fpsr_offset}]",
            "msr fpsr, {tmp}",
            fp = in(reg) fp,
            tmp = out(reg) _,
            fpcr_offset = const offset_of!(FpState, fpcr),
            fpsr_offset = const offset_of!(FpState, fpsr),
            options(nostack),
        );
    }
}

impl Thread {
    pub fn new(syscall_pc: usize, fault_pc: usize, system_sp: usize) -> Result<Self, ErrorCode> {
        if system_sp >= USER_ADDR_END || !is_aligned(system_sp, 16) {
            return Err(ErrorCode::InvalidUserAddr);
        }

        let Some(fault_frame) = system_sp.checked_sub(size_of::<FaultFrame>()) else {
            return Err(ErrorCode::InvalidUserAddr);
        };
        let Some(syscall_frame) = fault_frame.checked_sub(size_of::<SyscallFrame>()) else {
            return Err(ErrorCode::InvalidUserAddr);
        };

        let fp = FpState {
            regs: [0; 32],
            fpcr: 0,
            fpsr: 0,
        };

        Ok(Self {
            regs: [0; 31],
            sp: 0,
            pc: 0,
            pstate: USER_PSTATE,
            tpidr: 0,
            syscall_pc: syscall_pc,
            fault_pc: fault_pc,
            syscall_frame: UAddr::new(syscall_frame),
            fault_frame: UAddr::new(fault_frame),
            fp: UnsafeCell::new(fp),
        })
    }

    pub fn set_start_regs(&mut self, pc: usize, sp: usize) {
        self.pc = pc;
        self.sp = sp;
    }

    pub fn get_syscall_regs(&self) -> SyscallRegs {
        SyscallRegs {
            n: self.regs[8],
            a0: self.regs[0],
            a1: self.regs[1],
            a2: self.regs[2],
            a3: self.regs[3],
            a4: self.regs[4],
            a5: self.regs[5],
        }
    }

    pub fn set_syscall_retval(&mut self, retval: usize) {
        self.regs[0] = retval; // x0
    }

    pub fn write_regs(&mut self, kind: RegsKind, uslice: USlice) -> Result<(), ErrorCode> {
        let mut regs = MaybeUninit::<Regs>::uninit();
        let regs = unsafe { uslice.read_uninit(&mut regs)? };

        match kind {
            RegsKind::TpidrEl0 => {
                let tpidr = unsafe { regs.tpidr_el0 };
                if tpidr >= USER_ADDR_END {
                    return Err(ErrorCode::InvalidUserAddr);
                }

                self.tpidr = tpidr;
            }
            RegsKind::FpAndVector => return Err(ErrorCode::Unsupported),
        }

        Ok(())
    }

    pub fn copy_regs_from_current(
        &mut self,
        current: &Self,
        kind: RegsKind,
    ) -> Result<(), ErrorCode> {
        match kind {
            RegsKind::TpidrEl0 => {
                self.tpidr = current.tpidr;
            }
            RegsKind::FpAndVector => {
                // The latest state is in the registers. Write them to the
                // memory.
                save_fp_state(current.fp.get());
                *self.fp.get_mut() = unsafe { *current.fp.get() };
            }
        }

        Ok(())
    }

    pub fn save_fpu(&self) {
        save_fp_state(self.fp.get());
    }

    pub fn restore_fpu(&self) {
        restore_fp_state(self.fp.get());
    }

    /// Replaces all general-purpose registers with the frame in the user
    /// memory.
    pub fn jump(&mut self, frame: UAddr) -> Result<(), ErrorCode> {
        let uslice = USlice::new(frame, size_of::<SyscallFrame>())?;
        let mut frame = MaybeUninit::<SyscallFrame>::uninit();
        let frame = unsafe { uslice.read_uninit(&mut frame)? };

        if frame.pc >= USER_ADDR_END || frame.sp >= USER_ADDR_END {
            return Err(ErrorCode::InvalidUserAddr);
        }

        self.regs = frame.regs;
        self.sp = frame.sp;
        self.pc = frame.pc;
        self.pstate = USER_PSTATE | (frame.pstate & USER_PSTATE_MASK);
        Ok(())
    }

    /// Redirects the thread to userspace's system call handler.
    pub(super) fn redirect_to_syscall_handler(&mut self) -> Result<(), ErrorCode> {
        // Copy the registers to the syscall frame.
        let uslice = USlice::new(self.syscall_frame, size_of::<SyscallFrame>())?;
        uslice.write(SyscallFrame {
            regs: self.regs,
            sp: self.sp,
            pc: self.pc,
            pstate: self.pstate,
        })?;

        let frame_addr = self.syscall_frame.as_usize();
        self.regs[0] = frame_addr; // x0
        self.sp = frame_addr;
        self.pc = self.syscall_pc;
        self.pstate = USER_PSTATE;
        Ok(())
    }

    /// Redirects the thread to userspace's fault handler.
    pub(super) fn redirect_to_fault_handler(
        &mut self,
        fault: ftl_types::thread::Fault,
        addr: usize,
        info: usize,
    ) -> Result<(), ErrorCode> {
        // Copy the registers to the fault frame.
        let uslice = USlice::new(self.fault_frame, size_of::<FaultFrame>())?;
        uslice.write(FaultFrame {
            regs: self.regs,
            sp: self.sp,
            pc: self.pc,
            pstate: self.pstate,
            fault,
            addr,
            info,
            reserved: 0,
        })?;

        let frame_addr = self.fault_frame.as_usize();
        self.regs[0] = frame_addr; // x0
        self.sp = frame_addr;
        self.pc = self.fault_pc;
        self.pstate = USER_PSTATE;
        Ok(())
    }

    /// Switches to EL0.
    pub fn enter(thread: *const Thread) -> Result<Infallible, ErrorCode> {
        let t = unsafe { &*thread };
        if t.pc >= USER_ADDR_END || t.sp >= USER_ADDR_END {
            return Err(ErrorCode::InvalidUserAddr);
        }

        let kernel_sp = super::get_cpuvar().arch.kernel_sp;
        unsafe {
            asm!(
                // Discard the kernel stack. The next exception from EL0 starts
                // from the top of it.
                "mov sp, {kernel_sp}",
                "mov x30, {thread}",
                "ldr x0, [x30, #{sp_offset}]",
                "msr sp_el0, x0",
                "ldr x0, [x30, #{pc_offset}]",
                "msr elr_el1, x0",
                "ldr x0, [x30, #{pstate_offset}]",
                "msr spsr_el1, x0",
                "ldr x0, [x30, #{tpidr_offset}]",
                "msr tpidr_el0, x0",

                // Restore the registers.
                "ldp x0, x1, [x30, #({regs_offset} + 0 * 8)]",
                "ldp x2, x3, [x30, #({regs_offset} + 2 * 8)]",
                "ldp x4, x5, [x30, #({regs_offset} + 4 * 8)]",
                "ldp x6, x7, [x30, #({regs_offset} + 6 * 8)]",
                "ldp x8, x9, [x30, #({regs_offset} + 8 * 8)]",
                "ldp x10, x11, [x30, #({regs_offset} + 10 * 8)]",
                "ldp x12, x13, [x30, #({regs_offset} + 12 * 8)]",
                "ldp x14, x15, [x30, #({regs_offset} + 14 * 8)]",
                "ldp x16, x17, [x30, #({regs_offset} + 16 * 8)]",
                "ldp x18, x19, [x30, #({regs_offset} + 18 * 8)]",
                "ldp x20, x21, [x30, #({regs_offset} + 20 * 8)]",
                "ldp x22, x23, [x30, #({regs_offset} + 22 * 8)]",
                "ldp x24, x25, [x30, #({regs_offset} + 24 * 8)]",
                "ldp x26, x27, [x30, #({regs_offset} + 26 * 8)]",
                "ldp x28, x29, [x30, #({regs_offset} + 28 * 8)]",
                "ldr x30, [x30, #({regs_offset} + 30 * 8)]",

                // Restore PC, PSTATE, and SP_EL0, and switch to EL0 at once.
                "eret",
                kernel_sp = in(reg) kernel_sp,
                thread = in(reg) thread,
                regs_offset = const offset_of!(Thread, regs),
                sp_offset = const offset_of!(Thread, sp),
                pc_offset = const offset_of!(Thread, pc),
                pstate_offset = const offset_of!(Thread, pstate),
                tpidr_offset = const offset_of!(Thread, tpidr),
                options(noreturn)
            );
        }
    }
}

/// Switches to the next thread.
///
/// # Note
///
/// This function never returns. Drop lock guards before calling it.
pub(super) fn return_to_user(resched: Resched) -> ! {
    let mut resched = resched;
    loop {
        let thread = match scheduler::schedule(resched) {
            Dispatch::Thread(thread) => thread,
            Dispatch::Idle => {
                super::idle();
                resched = Resched::Init;
                continue;
            }
        };

        let current = &super::get_cpuvar().current_thread;
        let arch_thread = current.prepare_enter(thread);
        let Err(err) = Thread::enter(arch_thread);

        // Failed to enter the thread due to its invalid state. Terminate it.
        trace!("failed to enter a thread, terminating it: {:?}", err);
        if let Err(err) = current.thread().exit() {
            trace!("failed to exit the thread: {:?}", err);
        }

        resched = Resched::Block;
    }
}
