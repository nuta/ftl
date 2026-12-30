use core::arch::asm;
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

use super::gdt::GDT_USER_CS;
use super::gdt::GDT_USER_DS;
use super::vmspace::vaddr2paddr;
use crate::address::UAddr;
use crate::address::USlice;
use crate::address::VAddr;
use crate::arch;
use crate::arch::MIN_PAGE_SIZE;
use crate::arch::USER_ADDR_END;
use crate::memory::PAGE_ALLOCATOR;
use crate::memory::PageType;
use crate::scheduler;
use crate::scheduler::Dispatch;
use crate::scheduler::Resched;

pub(super) const XSTATE_MASK: u64 = (1 << 0) | (1 << 1) | (1 << 2); // x87 | SSE | AVX
pub(super) const MXCSR_INIT: u32 = 0x1f80; // All exceptions masked.

/// Initializes an XSAVE area.
fn init_xsave(ptr: *mut u8) {
    unsafe {
        // FCW (x87 FPU): All exceptions masked.
        ptr.add(0).cast::<u16>().write(0x37f);
        // MXCSR
        ptr.add(24).cast::<u32>().write(MXCSR_INIT);
        // XSTATE_BV
        ptr.add(512).cast::<u64>().write(XSTATE_MASK);
    }
}

#[derive(Debug)]
#[repr(C, packed)]
pub struct Thread {
    // IRET frame. The order is important!
    pub(super) rip: u64,
    pub(super) cs: u64,
    pub(super) rflags: u64,
    pub(super) rsp: u64,
    pub(super) ss: u64,
    // Other registers.
    pub(super) rax: u64,
    pub(super) rbx: u64,
    pub(super) rcx: u64,
    pub(super) rdx: u64,
    pub(super) rsi: u64,
    pub(super) rdi: u64,
    pub(super) rbp: u64,
    pub(super) r8: u64,
    pub(super) r9: u64,
    pub(super) r10: u64,
    pub(super) r11: u64,
    pub(super) r12: u64,
    pub(super) r13: u64,
    pub(super) r14: u64,
    pub(super) r15: u64,
    pub(super) gsbase: u64,
    pub(super) fsbase: u64,
    pub(super) xsave_ptr: u64,
    pub(super) syscall_pc: u64,
    pub(super) fault_pc: u64,
    pub(super) fault_frame: u64,
    pub(super) syscall_frame: u64,
}

fn xsave(xsave_ptr: u64) {
    unsafe {
        asm!(
            "xsaveopt64 [{}]",
            in(reg) xsave_ptr,
            in("eax") XSTATE_MASK & 0xffff_ffff,
            in("edx") XSTATE_MASK >> 32,
            options(nostack),
        );
    }
}

fn xrstor(xsave_ptr: u64) {
    unsafe {
        asm!(
            "xrstor64 [{}]",
            in(reg) xsave_ptr,
            in("eax") XSTATE_MASK & 0xffff_ffff,
            in("edx") XSTATE_MASK >> 32,
            options(nostack),
        );
    }
}

impl Drop for Thread {
    fn drop(&mut self) {
        let paddr = vaddr2paddr(VAddr::new(self.xsave_ptr as usize));
        // SAFETY: This thread owns the XSAVE page allocated by Thread::new.
        unsafe { PAGE_ALLOCATOR.free(paddr, MIN_PAGE_SIZE) };
    }
}

impl Thread {
    pub fn new(syscall_pc: usize, fault_pc: usize, system_sp: usize) -> Result<Self, ErrorCode> {
        if system_sp >= USER_ADDR_END || !is_aligned(system_sp, 16) {
            return Err(ErrorCode::InvalidUserAddr);
        }

        let fault_frame = system_sp.saturating_sub(size_of::<FaultFrame>());
        let syscall_frame = fault_frame.saturating_sub(size_of::<SyscallFrame>());

        let paddr = PAGE_ALLOCATOR
            .alloc(MIN_PAGE_SIZE, PageType::Zeroed)
            .ok_or(ErrorCode::OutOfMemory)?;
        let xsave = arch::paddr2vaddr(paddr);
        init_xsave(xsave.as_mut_ptr());

        Ok(Self {
            cs: GDT_USER_CS as u64,
            rflags: 0x202, // interrupts enabled
            ss: GDT_USER_DS as u64,
            rip: 0,
            rsp: 0,
            syscall_pc: syscall_pc as u64,
            fault_pc: fault_pc as u64,
            xsave_ptr: xsave.as_usize() as u64,
            fault_frame: fault_frame as u64,
            syscall_frame: syscall_frame as u64,
            rax: 0,
            rbx: 0,
            rcx: 0,
            rdx: 0,
            rsi: 0,
            rdi: 0,
            rbp: 0,
            r8: 0,
            r9: 0,
            r10: 0,
            r11: 0,
            r12: 0,
            r13: 0,
            r14: 0,
            r15: 0,
            gsbase: 0,
            fsbase: 0,
        })
    }

    pub fn set_start_regs(&mut self, pc: usize, sp: usize) {
        self.rip = pc as u64;
        self.rsp = sp as u64;
    }

    pub fn get_syscall_regs(&self) -> SyscallRegs {
        SyscallRegs {
            n: self.rax as usize,
            a0: self.rdi as usize,
            a1: self.rsi as usize,
            a2: self.rdx as usize,
            a3: self.r10 as usize,
            a4: self.r8 as usize,
            a5: self.r9 as usize,
        }
    }

    pub fn set_syscall_retval(&mut self, retval: usize) {
        self.rax = retval as u64;
    }

    pub fn write_regs(&mut self, kind: RegsKind, uslice: USlice) -> Result<(), ErrorCode> {
        let mut regs = MaybeUninit::<Regs>::uninit();
        let regs = unsafe { uslice.read_uninit(&mut regs)? };

        match kind {
            RegsKind::FsBase => {
                let fs_base = unsafe { regs.fs_base };
                if fs_base >= USER_ADDR_END {
                    return Err(ErrorCode::InvalidUserAddr);
                }

                self.fsbase = fs_base as u64;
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
            RegsKind::FsBase => self.fsbase = current.fsbase,
            RegsKind::FpAndVector => unsafe {
                // The latest state is in the registers. Write them to the
                // memory.
                xsave(current.xsave_ptr);

                core::ptr::copy_nonoverlapping(
                    current.xsave_ptr as *const u8,
                    self.xsave_ptr as *mut u8,
                    MIN_PAGE_SIZE, // FIXME: use the correct size
                );
            },
        }

        Ok(())
    }

    pub fn save_fpu(&self) {
        xsave(self.xsave_ptr);
    }

    pub fn restore_fpu(&self) {
        xrstor(self.xsave_ptr);
    }

    pub fn jump(&mut self, _frame: UAddr) -> Result<(), ErrorCode> {
        Err(ErrorCode::Unsupported)
    }

    pub fn enter(thread: *const Thread) -> Result<Infallible, ErrorCode> {
        // IRETQ causes an exception in kernel mode if RIP or RSP is non-canonical.
        let t = unsafe { &*thread };
        if t.rip as usize >= USER_ADDR_END || t.rsp as usize >= USER_ADDR_END {
            return Err(ErrorCode::InvalidUserAddr);
        }

        unsafe {
            asm!(
                "mov rsp, {}",
                "swapgs",
                "mov rax, [rsp + {gsbase_offset}]",
                "wrgsbase rax",
                "mov rax, [rsp + {fsbase_offset}]",
                "wrfsbase rax",
                "mov rax, [rsp + {rax_offset}]",
                "mov rbx, [rsp + {rbx_offset}]",
                "mov rcx, [rsp + {rcx_offset}]",
                "mov rdx, [rsp + {rdx_offset}]",
                "mov rsi, [rsp + {rsi_offset}]",
                "mov rdi, [rsp + {rdi_offset}]",
                "mov rbp, [rsp + {rbp_offset}]",
                "mov r8,  [rsp + {r8_offset}]",
                "mov r9,  [rsp + {r9_offset}]",
                "mov r10, [rsp + {r10_offset}]",
                "mov r11, [rsp + {r11_offset}]",
                "mov r12, [rsp + {r12_offset}]",
                "mov r13, [rsp + {r13_offset}]",
                "mov r14, [rsp + {r14_offset}]",
                "mov r15, [rsp + {r15_offset}]",
                // The RSP points to the beginning of *const Thread, which is
                // the beginning of an IRET stack frame.
                //
                // The instruction will restore RIP, RFLAGS, RSP, and segment
                // registers (CS and SS), which means it jumps to the user's code
                // and switches to the user's stack, at once.
                //
                // > IRET pops SS:RSP unconditionally off the interrupt stack frame
                // > only when it is executed in 64-bit mode
                // >
                // > 7.14.3 IRET in IA-32e Mode
                "iretq",
                in(reg) thread,
                gsbase_offset = const offset_of!(Thread, gsbase),
                fsbase_offset = const offset_of!(Thread, fsbase),
                rax_offset = const offset_of!(Thread, rax),
                rbx_offset = const offset_of!(Thread, rbx),
                rcx_offset = const offset_of!(Thread, rcx),
                rdx_offset = const offset_of!(Thread, rdx),
                rsi_offset = const offset_of!(Thread, rsi),
                rdi_offset = const offset_of!(Thread, rdi),
                rbp_offset = const offset_of!(Thread, rbp),
                r8_offset = const offset_of!(Thread, r8),
                r9_offset = const offset_of!(Thread, r9),
                r10_offset = const offset_of!(Thread, r10),
                r11_offset = const offset_of!(Thread, r11),
                r12_offset = const offset_of!(Thread, r12),
                r13_offset = const offset_of!(Thread, r13),
                r14_offset = const offset_of!(Thread, r14),
                r15_offset = const offset_of!(Thread, r15),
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
