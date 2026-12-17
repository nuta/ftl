use core::arch::asm;
use core::arch::naked_asm;
use core::mem::offset_of;

use ftl_types::syscall::Syscall;
use ftl_utils::alignment::align_down;
use ftl_utils::static_assert;

use super::FaultFrame;
use super::SyscallFrame;
use crate::signal::SignalSet;
use crate::types::errno::Errno;
use crate::types::signal::SigInfo;
use crate::types::signal::StackT;
use crate::types::sys::syscall::SYS_RT_SIGRETURN;
use crate::user::Pod;
use crate::user::UserPtr;

/// The initial PSTATE: no condition flags set.
const USER_PSTATE: usize = 0;

/// `mcontext_t` struct (`struct sigcontext` in Linux).
///
/// Linux appends `__reserved` for FP/SIMD state, which is in [`UContext`]
/// instead to keep this struct small.
#[derive(Clone, Copy)]
#[repr(C, align(16))]
pub struct UserContext {
    fault_address: usize,
    // The same layout as SyscallFrame. The kernel restores registers from
    // here. The order is important!
    regs: [usize; 31],
    sp: usize,
    pc: usize,
    pstate: usize,
}

unsafe impl Pod for UserContext {}

static_assert!(
    offset_of!(UserContext, regs) + size_of::<SyscallFrame>() <= size_of::<UserContext>()
);

/// `ucontext_t` struct.
#[repr(C)]
struct UContext {
    flags: usize,
    link: usize,
    stack: StackT,
    sigmask: SignalSet,
    // Linux reserves space for 1024-bit sigset_t for glibc.
    unused: [u8; 1024 / 8 - size_of::<SignalSet>()],
    mcontext: UserContext,
    // The extra contexts (e.g. FP/SIMD registers), terminated by a zeroed
    // header. We don't provide any of them for now.
    reserved: [u8; 4096],
}

static_assert!(offset_of!(UContext, mcontext) == 176);

/// The default signal restorer, used when `SA_RESTORER` is not set
/// (e.g. Golang).
#[unsafe(naked)]
extern "C" fn rt_sigreturn_trampoline() {
    naked_asm!(
        "mov x8, #{nr}",
        "svc #0",
        nr = const SYS_RT_SIGRETURN,
    );
}

#[repr(C)]
struct RtSigFrame {
    info: SigInfo,
    uc: UContext,
}

unsafe impl Pod for RtSigFrame {}

impl UserContext {
    pub fn from_syscall_frame(frame: &SyscallFrame) -> Self {
        Self {
            fault_address: 0,
            regs: frame.regs,
            sp: frame.sp,
            pc: frame.pc,
            pstate: frame.pstate,
        }
    }

    pub fn from_fault_frame(frame: &FaultFrame) -> Self {
        Self {
            fault_address: 0,
            regs: frame.regs,
            sp: frame.sp,
            pc: frame.pc,
            pstate: frame.pstate,
        }
    }

    pub fn sp(&self) -> usize {
        self.sp
    }

    pub fn enter_signal(
        &mut self,
        sp: usize,
        handler: usize,
        restorer: Option<usize>,
        info: SigInfo,
        stack: StackT,
        sigmask: SignalSet,
    ) -> Result<(), Errno> {
        // No red zone in arm64. SP must be aligned to 16 bytes.
        let frame = align_down(sp.wrapping_sub(size_of::<RtSigFrame>()), 16);

        let mut mcontext = *self;
        mcontext.fault_address = info.addr;

        UserPtr::new(frame).write(&RtSigFrame {
            info,
            uc: UContext {
                flags: 0,
                link: 0,
                stack,
                sigmask,
                unused: [0; 1024 / 8 - size_of::<SignalSet>()],
                mcontext,
                reserved: [0; 4096],
            },
        })?;

        let restorer = match restorer {
            Some(restorer) => restorer,
            None => rt_sigreturn_trampoline as *const () as usize,
        };

        // Call handler(signo, &info, &uc), and return to the restorer, which
        // calls rt_sigreturn(2).
        self.regs[0] = info.signo as usize;
        self.regs[1] = frame + offset_of!(RtSigFrame, info);
        self.regs[2] = frame + offset_of!(RtSigFrame, uc);
        self.regs[30] = restorer; // LR
        self.sp = frame;
        self.pc = handler;
        self.pstate = USER_PSTATE;
        Ok(())
    }

    pub fn return_from_signal(sp: usize) -> Result<(Self, SignalSet), Errno> {
        // SP points to RtSigFrame as we set in enter_signal.
        let uc = sp.wrapping_add(offset_of!(RtSigFrame, uc));
        let mcontext_addr = uc.wrapping_add(offset_of!(UContext, mcontext));
        let sigmask_addr = uc.wrapping_add(offset_of!(UContext, sigmask));
        let mcontext = UserPtr::<UserContext>::new(mcontext_addr).read()?;
        let sigmask = UserPtr::<SignalSet>::new(sigmask_addr).read()?;

        // The kernel ignores PSTATE bits other than the condition flags.
        Ok((mcontext, sigmask))
    }

    pub fn restore(&self) -> ! {
        unsafe {
            asm!(
                // We can't restore PC and all general-purpose registers at
                // once in EL0. Ask the kernel to restore all registers from
                // X0, which has the same layout as SyscallFrame.
                "svc #0",
                in("x8") Syscall::ThreadJump.as_usize(),
                in("x0") &self.regs,
                options(noreturn),
            )
        }
    }
}
