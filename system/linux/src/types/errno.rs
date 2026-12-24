use ftl::warn;
use ftl_types::error::ErrorCode;

use super::c_int;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(transparent)]
pub struct Errno(c_int);

impl Errno {
    pub const EPERM: Self = Self(1);
    pub const ENOENT: Self = Self(2);
    pub const ESRCH: Self = Self(3);
    pub const EINTR: Self = Self(4);
    pub const EIO: Self = Self(5);
    pub const ENXIO: Self = Self(6);
    pub const E2BIG: Self = Self(7);
    pub const ENOEXEC: Self = Self(8);
    pub const EBADF: Self = Self(9);
    pub const ECHILD: Self = Self(10);
    pub const EAGAIN: Self = Self(11);
    pub const EFAULT: Self = Self(14);
    pub const ENOTBLK: Self = Self(15);
    pub const EBUSY: Self = Self(16);
    pub const EEXIST: Self = Self(17);
    pub const EXDEV: Self = Self(18);
    pub const ENOMEM: Self = Self(12);
    pub const EACCES: Self = Self(13);
    pub const EMFILE: Self = Self(24);
    pub const ENOTTY: Self = Self(25);
    pub const ENODEV: Self = Self(19);
    pub const ENOTDIR: Self = Self(20);
    pub const EISDIR: Self = Self(21);
    pub const EINVAL: Self = Self(22);
    pub const EFBIG: Self = Self(27);
    pub const ENOSPC: Self = Self(28);
    pub const ESPIPE: Self = Self(29);
    pub const EROFS: Self = Self(30);
    pub const EPIPE: Self = Self(32);
    pub const ERANGE: Self = Self(34);
    pub const ENAMETOOLONG: Self = Self(36);
    pub const ENOLCK: Self = Self(37);
    pub const ENOSYS: Self = Self(38);
    pub const ENOTEMPTY: Self = Self(39);
    pub const ELOOP: Self = Self(40);
    pub const ENOTSOCK: Self = Self(88);
    pub const EDESTADDRREQ: Self = Self(89);
    pub const EMSGSIZE: Self = Self(90);
    pub const ENOPROTOOPT: Self = Self(92);
    pub const ENOTSUP: Self = Self(95);
    pub const EAFNOSUPPORT: Self = Self(97);
    pub const EADDRINUSE: Self = Self(98);
    pub const EADDRNOTAVAIL: Self = Self(99);
    pub const ECONNRESET: Self = Self(104);
    pub const EISCONN: Self = Self(106);
    pub const ENOTCONN: Self = Self(107);
    pub const ETIMEDOUT: Self = Self(110);
    pub const ECONNREFUSED: Self = Self(111);
    pub const EINPROGRESS: Self = Self(115);

    pub const fn as_int(self) -> c_int {
        self.0
    }
}

impl From<ErrorCode> for Errno {
    fn from(error: ErrorCode) -> Self {
        match error {
            ErrorCode::OutOfMemory => Self::ENOMEM,
            ErrorCode::NotAllowed => Self::EPERM,
            ErrorCode::AlreadyExists | ErrorCode::AlreadyMapped => Self::EEXIST,
            ErrorCode::InvalidState
            | ErrorCode::ThreadNotRunnable
            | ErrorCode::ThreadAlreadyStarted => Self::EBUSY,
            ErrorCode::PageAbsent | ErrorCode::BadAccess => Self::EFAULT,
            ErrorCode::Unsupported => Self::ENOTSUP,
            ErrorCode::UnknownSyscall => Self::ENOSYS,
            ErrorCode::TimedOut => Self::ETIMEDOUT,
            ErrorCode::TooManyHandles => Self::EMFILE,
            ErrorCode::HandleNotFound => Self::EBADF,
            ErrorCode::InvalidHandleId
            | ErrorCode::InvalidHandleType
            | ErrorCode::InvalidArg
            | ErrorCode::InvalidType
            | ErrorCode::InvalidUserAddr
            | ErrorCode::InvalidPageAttrs
            | ErrorCode::NotAligned
            | ErrorCode::PacketTooLong
            | ErrorCode::OutOfBounds => Self::EINVAL,
            // TODO: better errno
            _ => {
                warn!("unmapped error code: {:?}", error);
                Self::EINVAL
            }
        }
    }
}
