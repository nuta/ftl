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

    /// `from_raw` with `None` for `u32::MAX` (-1).
    pub fn from_raw_optional(raw: u32) -> Option<Self> {
        if raw == u32::MAX {
            return None;
        }

        Some(Self(raw))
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

    /// `from_raw` with `None` for `u32::MAX` (-1).
    pub fn from_raw_optional(raw: u32) -> Option<Self> {
        if raw == u32::MAX {
            return None;
        }

        Some(Self(raw))
    }

    pub fn as_u32(self) -> u32 {
        self.0
    }
}

/// Real, effective, and saved IDs.
#[derive(Clone, Copy)]
pub struct Ids<T> {
    pub real: T,
    pub effective: T,
    pub saved: T,
}

impl<T: Copy + PartialEq> Ids<T> {
    const fn new(id: T) -> Self {
        Self {
            real: id,
            effective: id,
            saved: id,
        }
    }

    /// Replaces the IDs. `None` leaves the ID unchanged.
    fn replace(self, real: Option<T>, effective: Option<T>, saved: Option<T>) -> Self {
        Self {
            real: real.unwrap_or(self.real),
            effective: effective.unwrap_or(self.effective),
            saved: saved.unwrap_or(self.saved),
        }
    }

    fn contains(self, id: T) -> bool {
        self.real == id || self.effective == id || self.saved == id
    }

    fn contains_all(self, other: Self) -> bool {
        self.contains(other.real) && self.contains(other.effective) && self.contains(other.saved)
    }
}

/// The user and group of a process.
#[derive(Clone, Copy)]
pub struct Credentials {
    pub uid: Ids<UId>,
    pub gid: Ids<GId>,
}

impl Credentials {
    pub const ROOT: Self = Self {
        uid: Ids::new(UId::ROOT),
        gid: Ids::new(GId::ROOT),
    };

    pub fn setuid(&mut self, uid: UId) -> Result<(), Errno> {
        // Root can change the UID.
        if self.uid.effective == UId::ROOT {
            self.uid = Ids::new(uid);
            return Ok(());
        }

        // Unprivileged processes can only switch to the real or saved ID.
        if uid == self.uid.real || uid == self.uid.saved {
            self.uid.effective = uid;
            return Ok(());
        }

        Err(Errno::EPERM)
    }

    pub fn setresuid(
        &mut self,
        real: Option<UId>,
        effective: Option<UId>,
        saved: Option<UId>,
    ) -> Result<(), Errno> {
        let new = self.uid.replace(real, effective, saved);

        if self.uid.effective == UId::ROOT || self.uid.contains_all(new) {
            self.uid = new;
            return Ok(());
        }

        Err(Errno::EPERM)
    }

    pub fn setgid(&mut self, gid: GId) -> Result<(), Errno> {
        // Root can change the GID.
        if self.uid.effective == UId::ROOT {
            self.gid = Ids::new(gid);
            return Ok(());
        }

        // Unprivileged processes can only switch to the real or saved ID.
        if gid == self.gid.real || gid == self.gid.saved {
            self.gid.effective = gid;
            return Ok(());
        }

        Err(Errno::EPERM)
    }

    pub fn setresgid(
        &mut self,
        real: Option<GId>,
        effective: Option<GId>,
        saved: Option<GId>,
    ) -> Result<(), Errno> {
        let new = self.gid.replace(real, effective, saved);

        if self.uid.effective == UId::ROOT || self.gid.contains_all(new) {
            self.gid = new;
            return Ok(());
        }

        Err(Errno::EPERM)
    }

    pub fn update_on_exec(&mut self) {
        self.uid.saved = self.uid.effective;
        self.gid.saved = self.gid.effective;
    }
}
