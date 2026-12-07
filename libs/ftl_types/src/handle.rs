use core::ops::BitOr;
use core::ops::BitOrAssign;

use crate::error::ErrorCode;

/// The largest valid handle ID.
///
/// This is defined to be slightly less than `isize::MAX` to allow for some
/// additional space for future use, like embedding few bits for flags.
#[cfg(target_pointer_width = "64")]
pub const HANDLE_ID_MAX: usize = 0x00ff_ffff;
#[cfg(target_pointer_width = "32")]
pub const HANDLE_ID_MAX: usize = 0x000f_ffff;

pub const CURRENT_HSPACE: HandleId = HandleId::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HandleId(usize);

impl HandleId {
    pub const fn new(id: usize) -> Self {
        Self(id)
    }

    pub const fn as_usize(&self) -> usize {
        self.0
    }
}

/// A set of allowed actions on a kernel object.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HandleRight(usize);

impl HandleRight {
    pub const NONE: Self = Self(0);
    pub const READ: Self = Self(1 << 0);
    pub const WRITE: Self = Self(1 << 1);
    pub const CHARGE: Self = Self(1 << 2);
    pub const DESTROY: Self = Self(1 << 3);
    pub const ALL: Self = Self(Self::READ.0 | Self::WRITE.0 | Self::CHARGE.0 | Self::DESTROY.0);

    pub const fn contains(&self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    pub const fn or(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub const fn as_raw(self) -> usize {
        self.0
    }

    pub const fn from_raw(raw: usize) -> Result<Self, ErrorCode> {
        if raw & !Self::ALL.0 != 0 {
            // Reject unknown bits.
            return Err(ErrorCode::InvalidArg);
        }

        Ok(Self(raw))
    }
}

impl BitOr for HandleRight {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self::Output {
        Self(self.0 | rhs.0)
    }
}

impl BitOrAssign for HandleRight {
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}
