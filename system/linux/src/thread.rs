use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::sync::Weak;
use core::cell::UnsafeCell;
use core::cmp::min;
use core::mem::MaybeUninit;
use core::mem::offset_of;
use core::sync::atomic::AtomicBool;
use core::sync::atomic::Ordering;

use ftl::mutex::Mutex;
use ftl::poll::Poll;
use ftl::trace;
use ftl::warn;
use ftl_types::error::ErrorCode;
use ftl_types::handle::HandleId;
use ftl_types::thread::FaultFrame;
use ftl_types::thread::Regs;
use ftl_types::thread::RegsKind;

use crate::arch::FAULT_REGS_SIZE;
use crate::arch::SyscallFrame;
use crate::arch::UserContext;
use crate::process::ExitStatus;
use crate::process::PId;
use crate::process::Process;
use crate::signal::DefaultAction;
use crate::signal::SigAction;
use crate::signal::SigDisposition;
use crate::signal::Signal;
use crate::signal::SignalDelivery;
use crate::signal::SignalSet;
use crate::types::c_int;
use crate::types::errno::Errno;
use crate::types::signal::MINSIGSTKSZ;
use crate::types::signal::SA_NODEFER;
use crate::types::signal::SA_ONSTACK;
use crate::types::signal::SA_RESETHAND;
use crate::types::signal::SI_USER;
use crate::types::signal::SIG_BLOCK;
use crate::types::signal::SIG_SETMASK;
use crate::types::signal::SIG_UNBLOCK;
use crate::types::signal::SS_AUTODISARM;
use crate::types::signal::SS_DISABLE;
use crate::types::signal::SS_ONSTACK;
use crate::types::signal::SigInfo;
use crate::types::signal::StackT;
use crate::types::sys::futex::FUTEX_BITSET_MATCH_ANY;
use crate::types::sys::sched::TASK_COMM_LEN;
use crate::vm::Vm;

pub const SYSTEM_STACK_SIZE: usize = 256 * 1024;

// The system stack area, followed by the cookie. The kernel uses the top of the
// stack for the fault frame and the system call frame. It is aligned to 16
// bytes, as required by x86-64 ABI.
#[repr(C, align(16))]
struct SystemStack {
    stack: UnsafeCell<MaybeUninit<[u8; SYSTEM_STACK_SIZE]>>,
    fault_regs: UnsafeCell<MaybeUninit<[u8; FAULT_REGS_SIZE]>>,
    cookie: Cookie,
}

// SAFETY: The stack is used by a single thread, or is written by kernel's trap
//         handler when the thread is not running.
unsafe impl Sync for SystemStack {}

const SYSTEM_SP_OFFSET: usize = offset_of!(SystemStack, fault_regs);

#[derive(Clone, Copy)]
struct AltStack {
    sp: usize,
    size: usize,
}

impl AltStack {
    fn contains(&self, sp: usize) -> bool {
        self.sp <= sp && sp - self.sp < self.size
    }
}

struct Mutable {
    sigmask: SignalSet,
    saved_sigmask: Option<SignalSet>,
    pending_signals: SignalSet,
    altstack: Option<AltStack>,
    exit_status: Option<c_int>,
    clear_child_tid: Option<usize>,
    name: [u8; TASK_COMM_LEN],
    killed: bool,
}

impl Mutable {
    fn altstack_info(&self, current_sp: usize) -> StackT {
        match self.altstack {
            Some(altstack) => {
                StackT {
                    sp: altstack.sp,
                    flags: if altstack.contains(current_sp) {
                        SS_ONSTACK
                    } else {
                        0
                    },
                    size: altstack.size,
                }
            }
            None => {
                StackT {
                    sp: 0,
                    flags: SS_DISABLE,
                    size: 0,
                }
            }
        }
    }
}

#[derive(PartialEq, Eq, Debug)]
pub enum Interrupt {
    Signal,
    Exit,
}

pub struct Thread {
    process: Arc<Process>,
    vm: Arc<Vm>,
    tid: PId,
    inner: ftl::thread::Thread,
    mutable: Mutex<Mutable>,
    system_stack: Box<SystemStack>,
    handling_fault: AtomicBool,
    sleep_poll: Arc<Poll>,
}

#[repr(align(16))]
struct Cookie {
    thread: Weak<Thread>,
}

impl Drop for Thread {
    fn drop(&mut self) {
        if let Err(err) = self.inner.destroy() {
            warn!("failed to destroy a thread: {:?}", err);
        }
    }
}

impl Thread {
    pub fn new(vm: Arc<Vm>, process: Arc<Process>, tid: PId) -> Result<Arc<Self>, ErrorCode> {
        let mut system_stack =
            Box::<SystemStack>::try_new_uninit().map_err(|_| ErrorCode::OutOfMemory)?;
        let syscall_pc = crate::arch::syscall_handler as *const () as usize;
        let fault_pc = crate::arch::fault_handler as *const () as usize;
        let system_sp = system_stack.as_ptr().addr() + SYSTEM_SP_OFFSET;

        // TODO: The system assumes that kernel won't touch the system stack until the
        //       thread is started. Should we document and guarantee this?
        let inner =
            ftl::thread::Thread::create(vm.quota(), vm.vmspace(), syscall_pc, fault_pc, system_sp)?;
        let sleep_poll = Arc::new(Poll::create()?);

        let thread = Arc::new_cyclic(|thread| {
            let cookie = Cookie {
                thread: thread.clone(),
            };
            unsafe { (&raw mut (*system_stack.as_mut_ptr()).cookie).write(cookie) };

            Thread {
                process,
                vm,
                tid,
                inner,
                mutable: Mutex::new(Mutable {
                    sigmask: SignalSet::empty(),
                    saved_sigmask: None,
                    pending_signals: SignalSet::empty(),
                    altstack: None,
                    exit_status: None,
                    clear_child_tid: None,
                    name: [0; TASK_COMM_LEN],
                    killed: false,
                }),
                system_stack: unsafe { system_stack.assume_init() },
                handling_fault: AtomicBool::new(false),
                sleep_poll,
            }
        });

        Ok(thread)
    }

    pub fn enter_fault_handler(&self) -> bool {
        self.handling_fault.swap(true, Ordering::Relaxed)
    }

    pub fn leave_fault_handler(&self) {
        let prev = self.handling_fault.swap(false, Ordering::Relaxed);
        debug_assert!(prev);
    }

    pub fn start(&self, entry: usize, sp: usize) -> Result<(), ErrorCode> {
        self.inner.start(entry, sp)
    }

    pub fn push_syscall_frame(&self, frame: SyscallFrame) -> usize {
        let stack: *mut u8 = self.system_stack.stack.get().cast();
        unsafe {
            let sp = stack
                .add(SYSTEM_STACK_SIZE - size_of::<FaultFrame>() - size_of::<SyscallFrame>())
                .cast::<SyscallFrame>();
            sp.write(frame);
            sp.addr()
        }
    }

    pub fn id(&self) -> HandleId {
        self.inner.id()
    }

    pub fn subscribe(&self, poll: &Poll, cookie: usize) -> Result<(), ErrorCode> {
        self.inner.subscribe(poll, cookie)
    }

    pub(crate) fn sleep_poll(&self) -> &Arc<Poll> {
        &self.sleep_poll
    }

    pub fn tid(&self) -> PId {
        self.tid
    }

    pub fn process(&self) -> Arc<Process> {
        self.process.clone()
    }

    /// Cleans up an exited thread.
    ///
    /// Note: Call this in the system's main loop.
    pub fn reap(&self) {
        // Clear the TID, and wake up the waiter.
        let clear_child_tid = self.mutable.lock().clear_child_tid;
        if let Some(uaddr) = clear_child_tid
            && let Err(err) = self.clear_child_tid(uaddr)
        {
            trace!("failed to clear child TID at {:#x}: {:?}", uaddr, err);
        }

        self.process.on_thread_exit(self);
    }

    /// Note: Call this in the system's main loop.
    fn clear_child_tid(&self, uaddr: usize) -> Result<(), Errno> {
        // Don't access uaddr directly. It is in a different address space
        // since we're in the system's main loop.
        self.vm.write(uaddr, &0u32.to_ne_bytes())?;

        let (futexes, key) = self.vm.futex_at(uaddr);
        futexes.wake(key, 1, FUTEX_BITSET_MATCH_ANY)?;
        Ok(())
    }

    pub fn set_clear_child_tid(&self, uaddr: Option<usize>) {
        self.mutable.lock().clear_child_tid = uaddr;
    }

    pub fn exit_status(&self) -> Option<c_int> {
        self.mutable.lock().exit_status
    }

    pub fn set_exit_status(&self, status: c_int) {
        self.mutable.lock().exit_status = Some(status);
    }

    pub fn vm(&self) -> &Arc<Vm> {
        &self.vm
    }

    #[cfg(target_arch = "x86_64")]
    pub fn set_tls(&self, tls: usize) -> Result<(), ErrorCode> {
        self.inner
            .write_regs(RegsKind::FsBase, Regs { fs_base: tls })
    }

    #[cfg(target_arch = "aarch64")]
    pub fn set_tls(&self, tls: usize) -> Result<(), ErrorCode> {
        self.inner
            .write_regs(RegsKind::TpidrEl0, Regs { tpidr_el0: tls })
    }

    #[cfg(target_arch = "x86_64")]
    pub fn copy_tls_to(&self, dest: &Thread) -> Result<(), ErrorCode> {
        self.copy_regs_to(dest, RegsKind::FsBase)
    }

    #[cfg(target_arch = "aarch64")]
    pub fn copy_tls_to(&self, dest: &Thread) -> Result<(), ErrorCode> {
        self.copy_regs_to(dest, RegsKind::TpidrEl0)
    }

    pub fn copy_regs_to(&self, dest: &Thread, kind: RegsKind) -> Result<(), ErrorCode> {
        self.inner.copy_regs_to(&dest.inner, kind)
    }

    pub fn name(&self) -> [u8; TASK_COMM_LEN] {
        self.mutable.lock().name
    }

    pub fn set_name(&self, name: &[u8]) {
        let len = min(name.len(), TASK_COMM_LEN - 1);
        let mut buf = [0; TASK_COMM_LEN];
        buf[..len].copy_from_slice(&name[..len]);
        self.mutable.lock().name = buf;
    }

    pub fn signal_mask(&self) -> SignalSet {
        self.mutable.lock().sigmask
    }

    pub fn set_signal_mask(&self, mask: SignalSet) {
        let mut mask = mask;

        // SIGKILL/SIGSTOP signals cannot be blocked.
        mask.remove(Signal::KILL);
        mask.remove(Signal::STOP);

        self.mutable.lock().sigmask = mask;
    }

    pub fn set_temporary_signal_mask(&self, mask: SignalSet) {
        let old = self.signal_mask();

        // Save the current signal mask to restore it later.
        self.mutable.lock().saved_sigmask = Some(old);

        self.set_signal_mask(mask);
    }

    pub fn revert_temporary_signal_mask(&self) {
        let saved = self.mutable.lock().saved_sigmask.take();
        if let Some(mask) = saved {
            self.set_signal_mask(mask);
        }
    }

    pub fn sigprocmask(&self, how: c_int, set: Option<SignalSet>) -> Result<SignalSet, Errno> {
        let old = self.signal_mask();
        let Some(set) = set else {
            return Ok(old);
        };

        let new = match how {
            SIG_BLOCK => old.union(set),
            SIG_UNBLOCK => old.difference(set),
            SIG_SETMASK => set,
            _ => return Err(Errno::EINVAL),
        };

        self.set_signal_mask(new);
        Ok(old)
    }

    pub fn sigaltstack(&self, new: Option<StackT>, current_sp: usize) -> Result<StackT, Errno> {
        let mut mutable = self.mutable.lock();

        let old = mutable.altstack_info(current_sp);

        let Some(new) = new else {
            // No new stack was specified. They just want to query the current
            // stack.
            return Ok(old);
        };

        if old.flags == SS_ONSTACK {
            // The user thread currently using the alternate stack.
            return Err(Errno::EPERM);
        }

        match new.flags & !SS_AUTODISARM {
            SS_DISABLE => {
                mutable.altstack = None;
            }
            0 | SS_ONSTACK => {
                if new.size < MINSIGSTKSZ {
                    return Err(Errno::ENOMEM);
                }

                mutable.altstack = Some(AltStack {
                    sp: new.sp,
                    size: new.size,
                });
            }
            _ => {
                return Err(Errno::EINVAL);
            }
        }

        Ok(old)
    }

    pub fn try_send_signal(&self, signal: Signal) -> Result<(), Errno> {
        let process = self.process();
        let action = process.get_signal_action(signal);
        if !signal.is_supported(action) {
            return Err(Errno::ENOTSUP);
        }

        match action.disposition() {
            SigDisposition::Ignore => return Ok(()),
            SigDisposition::Default => {
                match signal.default_action() {
                    DefaultAction::Ignore => return Ok(()),
                    DefaultAction::Stop | DefaultAction::Terminate => {}
                }
            }
            SigDisposition::Handler(_) => {}
        }

        self.mutable.lock().pending_signals.insert(signal);
        process.signal_wait_queue().notify(None);
        Ok(())
    }

    pub fn send_signal(&self, signal: Signal) {
        if let Err(error) = self.try_send_signal(signal) {
            trace!("failed to send signal {:?}: {:?}", signal, error);
        }
    }

    pub fn is_interrupted(&self) -> bool {
        self.check_interrupt().is_some()
    }

    /// Kills a thread.
    ///
    /// The thread notices and exits when it next checks for interrupts.
    pub fn kill(&self) {
        self.mutable.lock().killed = true;
    }

    pub fn check_interrupt(&self) -> Option<Interrupt> {
        let mutable = self.mutable.lock();
        if mutable.killed {
            return Some(Interrupt::Exit);
        }

        let blocked = mutable.sigmask;
        let has_signal = !mutable.pending_signals.difference(blocked).is_empty();
        drop(mutable);

        match self.process().interrupt(blocked) {
            None if has_signal => Some(Interrupt::Signal),
            interrupt => interrupt,
        }
    }

    /// Returns a signal that terminates the process.
    pub fn get_pending_fatal_signal(&self) -> Option<Signal> {
        // Read the pending signals in this thread.
        let mutable = self.mutable.lock();
        let thread_pending = mutable.pending_signals;
        let blocked = mutable.sigmask;
        drop(mutable);

        // Read the pending signals in the process.
        let process = self.process();
        let all_pending = thread_pending.union(process.pending_signals());

        // ... except the blocked signals.
        let mut pending = all_pending.difference(blocked);

        // Check each pending signal, and return if we find a signal that
        // terminates the process.
        while let Some(signal) = pending.take_first() {
            let action = process.get_signal_action(signal);
            let SigDisposition::Default = action.disposition() else {
                continue;
            };

            match signal.default_action() {
                DefaultAction::Terminate => return Some(signal),
                DefaultAction::Ignore | DefaultAction::Stop => continue,
            }
        }

        None
    }

    fn take_pending_signal(&self) -> Option<(Signal, SigAction)> {
        let process = self.process();
        let mut mutable = self.mutable.lock();
        let blocked = mutable.sigmask;

        // Get a pending signal delivered to this thread.
        if let Some(signal) = mutable.pending_signals.difference(blocked).take_first() {
            mutable.pending_signals.remove(signal);
            drop(mutable);
            return Some((signal, process.get_signal_action(signal)));
        }

        drop(mutable);

        // Get a pending signal delivered to the process.
        process.take_pending_signal(blocked)
    }

    /// Modifies `ctx` to call the handler of a pending signal, if any.
    pub fn handle_pending_signal(
        &self,
        ctx: &mut UserContext,
    ) -> Result<Option<SignalDelivery>, Errno> {
        loop {
            let Some((signal, action)) = self.take_pending_signal() else {
                // No pending signal to deliver.
                return Ok(None);
            };

            match action.disposition() {
                SigDisposition::Handler(handler) => {
                    let info = SigInfo::new(signal.number(), SI_USER, 0);
                    self.enter_signal(ctx, signal, action, handler, info)?;
                    return Ok(Some(SignalDelivery::Handled));
                }
                SigDisposition::Ignore => {
                    // Handle the next pending signal.
                    continue;
                }
                SigDisposition::Default => {
                    match signal.default_action() {
                        DefaultAction::Terminate => {
                            self.process().exit(ExitStatus::Signaled(signal));
                            return Ok(Some(SignalDelivery::Terminated));
                        }
                        DefaultAction::Ignore | DefaultAction::Stop => continue,
                    }
                }
            }
        }
    }

    pub fn force_signal(&self, ctx: &mut UserContext, signal: Signal, info: SigInfo) -> bool {
        let action = self.process().get_signal_action(signal);
        let SigDisposition::Handler(handler) = action.disposition() else {
            return false;
        };

        if self.signal_mask().contains(signal) {
            return false;
        }

        self.enter_signal(ctx, signal, action, handler, info)
            .is_ok()
    }

    fn enter_signal(
        &self,
        ctx: &mut UserContext,
        signal: Signal,
        action: SigAction,
        handler: usize,
        info: SigInfo,
    ) -> Result<(), Errno> {
        let mut mutable = self.mutable.lock();
        let current_sigmask = mutable.sigmask;

        // The mask to restore in rt_sigreturn.
        let saved_sigmask = match mutable.saved_sigmask.take() {
            Some(saved) => saved,
            None => mutable.sigmask,
        };

        let mut sp = ctx.sp();
        let stack = mutable.altstack_info(sp);
        if action.flags() & SA_ONSTACK != 0
            && let Some(altstack) = mutable.altstack
            && !altstack.contains(sp)
        {
            sp = altstack.sp + altstack.size;
        }

        drop(mutable);

        let mut blocked = current_sigmask.union(action.mask());
        if action.flags() & SA_NODEFER == 0 {
            blocked.insert(signal);
        }
        self.set_signal_mask(blocked);

        if action.flags() & SA_RESETHAND != 0 {
            // Reset the signal handler to the default.
            let new_action = action.with_default_handler();
            self.process().sigaction(signal, Some(new_action));
        }

        if let Err(errno) =
            ctx.enter_signal(sp, handler, action.restorer(), info, stack, saved_sigmask)
        {
            warn!("failed to set up the frame for {:?}: {:?}", signal, errno);
            return Err(errno);
        }

        Ok(())
    }

    /// # Safety
    ///
    /// `system_sp` must be the thread's system stack pointer which we created
    /// in [`Thread::new`]. Also, the caller must ensure that the thread is
    /// not freed.
    pub unsafe fn from_system_sp<'a>(system_sp: usize) -> &'a Thread {
        let stack = (system_sp - SYSTEM_SP_OFFSET) as *const SystemStack;
        let cookie = unsafe { &(*stack).cookie };
        unsafe { &*cookie.thread.as_ptr() }
    }
}
