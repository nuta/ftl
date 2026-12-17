use crate::error::ErrorCode;
use crate::vmspace::PageAttrs;

#[repr(usize)]
pub enum ExitReason {
    Success = 0,
    Panic = 1,
    Errored = 2,
}

#[repr(usize)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegsKind {
    #[cfg(target_arch = "x86_64")]
    FsBase = 1,
    FpAndVector = 2,
    #[cfg(target_arch = "aarch64")]
    TpidrEl0 = 3,
}

impl RegsKind {
    pub const fn from_usize(value: usize) -> Option<Self> {
        match value {
            #[cfg(target_arch = "x86_64")]
            value if value == Self::FsBase as usize => Some(Self::FsBase),
            value if value == Self::FpAndVector as usize => Some(Self::FpAndVector),
            #[cfg(target_arch = "aarch64")]
            value if value == Self::TpidrEl0 as usize => Some(Self::TpidrEl0),
            _ => None,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub union Regs {
    #[cfg(target_arch = "x86_64")]
    pub fs_base: usize,
    #[cfg(target_arch = "aarch64")]
    pub tpidr_el0: usize,
}

pub struct SyscallRegs {
    pub n: usize,
    pub a0: usize,
    pub a1: usize,
    pub a2: usize,
    pub a3: usize,
    pub a4: usize,
    pub a5: usize,
}

#[cfg(target_arch = "x86_64")]
#[repr(C)]
pub struct SyscallFrame {
    pub rsp: usize,
    pub rip: usize,
}

#[cfg(target_arch = "aarch64")]
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SyscallFrame {
    pub regs: [usize; 31],
    pub sp: usize,
    pub pc: usize,
    pub pstate: usize,
}

/// The user fault type.
#[repr(usize)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    DivideError = 0,
    Debug = 1,
    Breakpoint = 3,
    InvalidOpcode = 6,
    StackSegmentFault = 12,
    GeneralProtectionFault = 13,
    PageFault = 14,
    FloatingPointError = 16,
    AlignmentCheck = 17,
    SimdFloatingPoint = 19,
}

#[cfg(target_arch = "x86_64")]
pub const X64_USER_CS: usize = 0x2b;
#[cfg(target_arch = "x86_64")]
pub const X64_USER_SS: usize = 0x23;

#[cfg(target_arch = "x86_64")]
#[repr(C)]
#[derive(Clone, Copy)]
pub struct FaultFrame {
    pub rdi: usize,
    // IRET frame. The order is important!
    pub rip: usize,
    pub cs: usize,
    pub rflags: usize,
    pub rsp: usize,
    pub ss: usize,
    pub fault: Fault,
    pub addr: usize,
    pub info: usize,
}

#[cfg(target_arch = "aarch64")]
#[repr(C)]
#[derive(Clone, Copy)]
pub struct FaultFrame {
    // The same layout as SyscallFrame. The order is important!
    pub regs: [usize; 31],
    pub sp: usize,
    pub pc: usize,
    pub pstate: usize,
    pub fault: Fault,
    pub addr: usize,
    pub info: usize,
    /// A padding to keep the frame 16-byte aligned.
    pub reserved: usize,
}

/// The details of a page fault, stored in [`FaultFrame::info`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(transparent)]
pub struct PageFaultInfo(usize);

impl PageFaultInfo {
    pub const fn new(access: PageAttrs) -> Self {
        Self(access.as_raw())
    }

    pub const fn with_reason(self, reason: ErrorCode) -> Self {
        Self((self.0 & 0xff) | ((reason.as_usize() & 0xff) << 8))
    }

    pub const fn from_raw(info: usize) -> Self {
        Self(info)
    }

    pub const fn into_raw(self) -> usize {
        self.0
    }

    /// The access type that caused the page fault.
    pub const fn access(self) -> PageAttrs {
        PageAttrs::from_raw_truncated(self.0)
    }

    pub const fn reason(self) -> ErrorCode {
        ErrorCode::from_usize((self.0 >> 8) & 0xff)
    }
}
