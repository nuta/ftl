use core::arch::naked_asm;

use ftl_types::syscall::Syscall;
use ftl_types::thread::Fault;
use ftl_utils::static_assert;

mod context;
mod usercopy;

pub use context::UserContext;
pub use usercopy::recover_from_unresolved_fault;
pub use usercopy::recover_from_usercopy_fault;
pub use usercopy::trigger_read_fault;
pub use usercopy::trigger_write_fault;
pub use usercopy::usercopy;
pub use usercopy::usercopy_cstr;

/// The system call frame. Unlike x64, the kernel saves all registers here
/// (see [`ftl_types::thread::SyscallFrame`]).
#[derive(Clone, Copy)]
#[repr(C)]
pub struct SyscallFrame {
    pub regs: [usize; 31],
    pub sp: usize,
    pub pc: usize,
    pub pstate: usize,
}

static_assert!(size_of::<SyscallFrame>() == size_of::<ftl_types::thread::SyscallFrame>());

impl SyscallFrame {
    pub fn nr(&self) -> usize {
        self.regs[8]
    }

    pub fn arg0(&self) -> usize {
        self.regs[0]
    }

    pub fn arg1(&self) -> usize {
        self.regs[1]
    }

    pub fn arg2(&self) -> usize {
        self.regs[2]
    }

    pub fn arg3(&self) -> usize {
        self.regs[3]
    }

    pub fn arg4(&self) -> usize {
        self.regs[4]
    }

    pub fn arg5(&self) -> usize {
        self.regs[5]
    }

    pub fn set_retval(&mut self, retval: isize) {
        self.regs[0] = retval as usize;
    }

    pub fn sp(&self) -> usize {
        self.sp
    }

    pub fn set_sp(&mut self, sp: usize) {
        self.sp = sp;
    }
}

#[unsafe(naked)]
pub extern "C" fn syscall_handler() -> ! {
    // SP = The system call frame written by the kernel.
    naked_asm!(
        "mov x0, sp", // handle_syscall argument
        "bl {handle_syscall}",

        // Restore the user registers from the frame.
        "mov sp, x0",
        "b {restore_regs}",
        handle_syscall = sym crate::syscall::handle_syscall,
        restore_regs = sym restore_regs,
    )
}

/// The fault frame. Unlike x64, the kernel saves all registers here (see
/// [`ftl_types::thread::FaultFrame`]).
#[repr(C)]
pub struct FaultFrame {
    pub regs: [usize; 31],
    pub sp: usize,
    pub pc: usize,
    pub pstate: usize,
    pub fault: Fault,
    pub addr: usize,
    pub info: usize,
    pub reserved: usize,
}

static_assert!(size_of::<FaultFrame>() == size_of::<ftl_types::thread::FaultFrame>());

impl FaultFrame {
    pub fn pc(&self) -> usize {
        self.pc
    }

    pub fn sp(&self) -> usize {
        self.sp
    }
}

/// No registers are saved in the system's fault handler.
pub const FAULT_REGS_SIZE: usize = 0;

#[unsafe(naked)]
pub extern "C" fn fault_handler() -> ! {
    // X0 = The fault frame (also the top of the system stack).
    // SP = The user (or system) SP when the fault occurred.
    naked_asm!(
        // Check if the fault happened while using the system stack (i.e. in the
        // system's system call handler).
        "mov x1, sp",
        "sub x1, x0, x1", // system sp - faulted sp
        "mov x2, #{system_stack_size}",
        "cmp x1, x2",

        // If X1 < system_stack_size, SP was in the system stack. Keep using it.
        "b.lo 2f",

        // Otherwise, set the X0 (top of the system stack) to SP.
        "mov sp, x0",
        "2:",

        // Align down to 16 bytes. AND cannot take SP as the source operand.
        "mov x1, sp",
        "and x1, x1, #-16",
        "mov sp, x1",

        "bl {handle_fault}",

        // Restore the user registers from the frame (X0).
        "mov x8, #{thread_jump}",
        "svc #0",
        handle_fault = sym crate::fault::handle_fault,
        system_stack_size = const crate::thread::SYSTEM_STACK_SIZE,
        thread_jump = const Syscall::ThreadJump.as_usize(),
    )
}

#[unsafe(naked)]
pub extern "C" fn restore_regs() -> ! {
    // SP = The system call frame.
    naked_asm!(
        // We can't restore PC and all general-purpose registers at once in
        // EL0. Ask the kernel to restore all registers from the frame.
        "mov x0, sp",
        "mov x8, #{thread_jump}",
        "svc #0",
        thread_jump = const Syscall::ThreadJump.as_usize(),
    )
}
