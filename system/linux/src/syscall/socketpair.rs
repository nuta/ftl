use super::SyscallResult;
use crate::net::UnixSocket;
use crate::net::UnixSocketKind;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::errno::Errno;
use crate::types::sys::fcntl::O_RDWR;
use crate::types::sys::socket::AF_UNIX;
use crate::types::sys::socket::SOCK_CLOEXEC;
use crate::types::sys::socket::SOCK_NONBLOCK;
use crate::types::sys::socket::SOCK_SEQPACKET;
use crate::types::sys::socket::SOCK_STREAM;
use crate::user::UserPtr;

const SUPPORTED_FLAGS: c_int = SOCK_CLOEXEC | SOCK_NONBLOCK;

pub fn sys_socketpair(
    current: &Thread,
    domain: c_int,
    socket_type: c_int,
    protocol: c_int,
    sv: UserPtr<[c_int; 2]>,
) -> Result<SyscallResult, Errno> {
    if domain != AF_UNIX {
        return Err(Errno::EAFNOSUPPORT);
    }

    let kind = match socket_type & !SUPPORTED_FLAGS {
        SOCK_STREAM => UnixSocketKind::Stream,
        SOCK_SEQPACKET => UnixSocketKind::SeqPacket,
        _ => return Err(Errno::ENOTSUP),
    };

    if protocol != 0 {
        return Err(Errno::ENOTSUP);
    }

    let (a, b) = UnixSocket::pair(kind)?;
    let flags = O_RDWR | (socket_type & SUPPORTED_FLAGS);
    let process = current.process();
    let (fd_a, fd_b) = process.fd_table().lock().insert2(a, flags, b, flags)?;
    sv.write(&[fd_a, fd_b])?;

    Ok(SyscallResult::Done(0))
}
