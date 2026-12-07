use crate::error::ErrorCode;

#[repr(usize)]
pub enum Syscall {
    HandleClose = 0,
    HandleDuplicate = 1,
    HSpaceCreate = 2,
    HSpaceMove = 3,
    ThreadCreate = 4,
    ThreadStart = 5,
    ThreadWriteRegs = 6,
    ThreadCopyRegs = 7,
    ThreadSubscribe = 8,
    ThreadExit = 9,
    ThreadDestroy = 10,
    QuotaCreate = 11,
    QuotaLimit = 12,
    VmSpaceCreate = 13,
    VmSpaceClone = 14,
    VmSpaceMap = 15,
    VmSpaceUnmap = 16,
    VmSpacePermit = 17,
    VmoCreateZeroed = 18,
    VmoCreateUser = 19,
    VmoSnapshot = 20,
    VmoRead = 21,
    VmoWrite = 22,
    VmoSupply = 23,
    PollCreate = 24,
    PollWait = 25,
    PollWaitUntil = 26,
    PollNotify = 27,
    NicCreateVirtual = 28,
    NicBind = 29,
    NicUnbind = 30,
    NicRecv = 31,
    NicSend = 32,
    NicSubscribe = 33,
    ConsoleRead = 34,
    ConsoleWrite = 35,
    ConsoleSubscribe = 36,
    MonoTimeRead = 37,
    WallTimeRead = 38,
    RandomRead = 39,
    ThreadYield = 40,
    BlkRead = 41,
    BlkWrite = 42,
    BlkSubscribe = 43,
    // Note: Do not forget to update Syscall::END when adding a new syscall.
}

impl Syscall {
    pub const BASE: usize = usize::MAX - 0x1000;
    const END: usize = Self::BASE + Self::BlkSubscribe as usize;

    pub const fn as_usize(self) -> usize {
        Self::BASE + self as usize
    }

    pub fn from_usize(value: usize) -> Option<Self> {
        if (Self::BASE..=Self::END).contains(&value) {
            // SAFETY: Discriminants are in [BASE..=END].
            Some(unsafe { core::mem::transmute::<usize, Self>(value - Self::BASE) })
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SysRetVal(usize);

impl SysRetVal {
    const ERROR_SHIFT: u32 = usize::BITS - 8;
    const ERROR_MASK: usize = 0x7f;
    pub const VALUE_MAX: usize = (1 << Self::ERROR_SHIFT) - 1;

    pub fn new(value: usize, result: Result<(), ErrorCode>) -> Self {
        let code = match result {
            Ok(()) => 0,
            Err(err) => (-(err as isize)) as usize,
        };

        Self((code << Self::ERROR_SHIFT) | value)
    }

    pub const fn from_usize(raw: usize) -> Self {
        Self(raw)
    }

    pub const fn as_usize(self) -> usize {
        self.0
    }

    pub const fn value(self) -> usize {
        self.0 & Self::VALUE_MAX
    }

    pub fn result(self) -> Result<(), ErrorCode> {
        let code = (self.0 >> Self::ERROR_SHIFT) & Self::ERROR_MASK;
        if code == 0 {
            return Ok(());
        }

        Err(ErrorCode::from_usize((-(code as isize)) as usize))
    }
}
