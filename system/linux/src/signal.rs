use alloc::vec::Vec;

use crate::types;
use crate::types::c_int;
use crate::types::errno::Errno;
use crate::types::signal::NSIG;
use crate::types::signal::SA_NOCLDWAIT;
use crate::types::signal::SA_RESTORER;
use crate::types::signal::SIG_DFL;
use crate::types::signal::SIG_IGN;
use crate::types::signal::SIGBUS;
use crate::types::signal::SIGCHLD;
use crate::types::signal::SIGCONT;
use crate::types::signal::SIGFPE;
use crate::types::signal::SIGILL;
use crate::types::signal::SIGKILL;
use crate::types::signal::SIGPIPE;
use crate::types::signal::SIGSEGV;
use crate::types::signal::SIGSTOP;
use crate::types::signal::SIGTRAP;
use crate::types::signal::SIGTSTP;
use crate::types::signal::SIGTTIN;
use crate::types::signal::SIGTTOU;
use crate::types::signal::SIGURG;
use crate::types::signal::SIGWINCH;
use crate::user::Pod;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DefaultAction {
    Terminate,
    Ignore,
    Stop,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SignalDelivery {
    Handled,
    Terminated,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Signal(u8);

impl Signal {
    pub const KILL: Self = Self(SIGKILL as u8);
    pub const PIPE: Self = Self(SIGPIPE as u8);
    pub const SEGV: Self = Self(SIGSEGV as u8);
    pub const BUS: Self = Self(SIGBUS as u8);
    pub const FPE: Self = Self(SIGFPE as u8);
    pub const ILL: Self = Self(SIGILL as u8);
    pub const TRAP: Self = Self(SIGTRAP as u8);
    pub const STOP: Self = Self(SIGSTOP as u8);
    pub const CHLD: Self = Self(SIGCHLD as u8);

    pub fn from_raw(raw: c_int) -> Result<Self, Errno> {
        if raw <= 0 || raw >= NSIG {
            return Err(Errno::EINVAL);
        }

        Ok(Self(raw as u8))
    }

    pub fn number(self) -> c_int {
        self.0.into()
    }

    pub fn default_action(self) -> DefaultAction {
        match self.number() {
            SIGCHLD | SIGCONT | SIGURG | SIGWINCH => DefaultAction::Ignore,
            SIGSTOP | SIGTSTP | SIGTTIN | SIGTTOU => DefaultAction::Stop,
            _ => DefaultAction::Terminate,
        }
    }

    pub fn is_supported(self, action: SigAction) -> bool {
        let SigDisposition::Default = action.disposition() else {
            return true;
        };

        self.default_action() != DefaultAction::Stop
    }

    pub fn is_uncatchable(self) -> bool {
        self == Self::KILL || self == Self::STOP
    }

    fn index(self) -> usize {
        usize::from(self.0 - 1)
    }

    fn bit(self) -> u64 {
        1 << self.index()
    }
}

#[derive(Clone, Copy)]
#[repr(transparent)]
pub struct SignalSet(u64);

unsafe impl Pod for SignalSet {}

impl SignalSet {
    pub const fn empty() -> Self {
        Self(0)
    }

    pub const fn from_raw(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn to_raw(self) -> u64 {
        self.0
    }

    pub fn insert(&mut self, signal: Signal) {
        self.0 |= signal.bit();
    }

    pub fn remove(&mut self, signal: Signal) {
        self.0 &= !signal.bit();
    }

    pub fn is_empty(&self) -> bool {
        self.0 == 0
    }

    pub fn contains(&self, signal: Signal) -> bool {
        self.0 & signal.bit() != 0
    }

    pub fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub fn difference(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    pub fn take_first(&mut self) -> Option<Signal> {
        if self.is_empty() {
            return None;
        }

        let index = self.0.trailing_zeros() as u8;
        let signal = Signal(index + 1);
        self.remove(signal);
        Some(signal)
    }
}

const NUM_SIGNALS: usize = NSIG as usize - 1;

pub struct SignalMap<T> {
    actions: Vec<T>,
}

impl<T: Copy> SignalMap<T> {
    pub fn new(default: T) -> Result<Self, Errno> {
        let mut actions = Vec::new();
        if actions.try_reserve_exact(NUM_SIGNALS).is_err() {
            return Err(Errno::ENOMEM);
        }

        actions.resize(NUM_SIGNALS, default);
        Ok(Self { actions })
    }

    pub fn fork(&self) -> Result<Self, Errno> {
        let mut actions = Vec::new();
        if actions.try_reserve_exact(NUM_SIGNALS).is_err() {
            return Err(Errno::ENOMEM);
        }

        actions.extend_from_slice(&self.actions);
        Ok(Self { actions })
    }
}

impl<T> SignalMap<T> {
    pub fn get(&self, signal: Signal) -> &T {
        &self.actions[signal.index()]
    }

    pub fn set(&mut self, signal: Signal, action: T) {
        self.actions[signal.index()] = action;
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.actions.iter_mut()
    }
}

#[derive(Clone, Copy)]
pub enum SigDisposition {
    Default,
    Ignore,
    Handler(usize),
}

#[derive(Clone, Copy)]
pub struct SigAction {
    disposition: SigDisposition,
    flags: usize,
    restorer: usize,
    mask: SignalSet,
}

impl SigAction {
    pub const fn default() -> Self {
        Self {
            disposition: SigDisposition::Default,
            flags: 0,
            restorer: 0,
            mask: SignalSet::empty(),
        }
    }

    pub fn from_raw(action: types::signal::SigAction) -> Self {
        let disposition = match action.handler {
            SIG_DFL => SigDisposition::Default,
            SIG_IGN => SigDisposition::Ignore,
            handler => SigDisposition::Handler(handler),
        };

        Self {
            disposition,
            flags: action.flags,
            restorer: action.restorer,
            mask: SignalSet::from_raw(action.mask),
        }
    }

    pub fn to_raw(self) -> types::signal::SigAction {
        let handler = match self.disposition {
            SigDisposition::Default => SIG_DFL,
            SigDisposition::Ignore => SIG_IGN,
            SigDisposition::Handler(handler) => handler,
        };

        types::signal::SigAction {
            handler,
            flags: self.flags,
            restorer: self.restorer,
            mask: self.mask.to_raw(),
        }
    }

    pub fn disposition(self) -> SigDisposition {
        self.disposition
    }

    /// Checks if exited children should be reaped automatically.
    pub fn ignores_children(self) -> bool {
        match self.disposition {
            SigDisposition::Ignore => true,
            SigDisposition::Default | SigDisposition::Handler(_) => self.flags & SA_NOCLDWAIT != 0,
        }
    }

    pub fn reset_on_exec(self) -> Self {
        let disposition = match self.disposition {
            SigDisposition::Ignore => SigDisposition::Ignore,
            SigDisposition::Default | SigDisposition::Handler(_) => SigDisposition::Default,
        };

        Self {
            disposition,
            ..Self::default()
        }
    }

    pub fn with_default_handler(self) -> Self {
        Self {
            disposition: SigDisposition::Default,
            ..self
        }
    }

    pub fn flags(self) -> usize {
        self.flags
    }

    /// The user address to a function that returns from the signal handler.
    pub fn restorer(self) -> Option<usize> {
        if self.flags & SA_RESTORER == 0 {
            return None;
        }

        Some(self.restorer)
    }

    pub fn mask(self) -> SignalSet {
        self.mask
    }
}
