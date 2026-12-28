use crate::types::errno::Errno;

/// A user ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UId(u32);

impl UId {
    pub const ROOT: Self = Self(0);

    pub fn from_raw(raw: u32) -> Result<Self, Errno> {
        if raw == u32::MAX {
            return Err(Errno::EINVAL);
        }

        Ok(Self(raw))
    }

    pub fn as_u32(self) -> u32 {
        self.0
    }
}

/// A group ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GId(u32);

impl GId {
    pub const ROOT: Self = Self(0);

    pub fn from_raw(raw: u32) -> Result<Self, Errno> {
        if raw == u32::MAX {
            return Err(Errno::EINVAL);
        }

        Ok(Self(raw))
    }

    pub fn as_u32(self) -> u32 {
        self.0
    }
}

/// The user and group of a process.
#[derive(Clone, Copy)]
pub struct Credentials {
    pub uid: UId,
    pub gid: GId,
}

impl Credentials {
    pub const ROOT: Self = Self {
        uid: UId::ROOT,
        gid: GId::ROOT,
    };
}
