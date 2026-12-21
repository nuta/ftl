use alloc::sync::Arc;

use super::SyscallResult;
use crate::net::UnixSocket;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::c_long;
use crate::types::errno::Errno;
use crate::types::sys::fcntl::O_RDWR;
use crate::types::sys::socket::AF_INET;
use crate::types::sys::socket::AF_UNIX;
use crate::types::sys::socket::IPPROTO_TCP;
use crate::types::sys::socket::IPPROTO_UDP;
use crate::types::sys::socket::SOCK_CLOEXEC;
use crate::types::sys::socket::SOCK_DGRAM;
use crate::types::sys::socket::SOCK_NONBLOCK;
use crate::types::sys::socket::SOCK_STREAM;
use crate::vfs::FileLike;

const SUPPORTED_FLAGS: c_int = SOCK_CLOEXEC | SOCK_NONBLOCK;

pub fn sys_socket(
    current: &Thread,
    domain: c_int,
    socket_type: c_int,
    protocol: c_int,
) -> Result<SyscallResult, Errno> {
    if domain != AF_INET && domain != AF_UNIX {
        return Err(Errno::EAFNOSUPPORT);
    }

    let process = current.process();
    let network = process.global().network();

    let socket: Arc<dyn FileLike> = match (domain, socket_type & !SUPPORTED_FLAGS, protocol) {
        (AF_INET, SOCK_STREAM, 0 | IPPROTO_TCP) => {
            network.create_tcp_socket().map_err(Errno::from)?
        }
        (AF_INET, SOCK_DGRAM, 0 | IPPROTO_UDP) => {
            network.create_udp_socket().map_err(Errno::from)?
        }
        (AF_UNIX, SOCK_STREAM, 0) => UnixSocket::new()?,
        _ => return Err(Errno::ENOTSUP),
    };

    let fd = process
        .fd_table()
        .lock()
        .insert(socket, O_RDWR | (socket_type & SUPPORTED_FLAGS))?;

    Ok(SyscallResult::Done(fd as c_long))
}
