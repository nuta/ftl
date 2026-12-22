use core::cmp::min;

use super::SyscallResult;
use super::sendmsg::SUPPORTED_FLAGS;
use super::sendmsg::do_sendmsg;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::c_long;
use crate::types::c_unsigned;
use crate::types::errno::Errno;
use crate::types::limits::IOV_MAX;
use crate::types::sys::socket::MmsgHdr;
use crate::user::UserPtr;

pub fn sys_sendmmsg(
    current: &Thread,
    fd: c_int,
    msgs: UserPtr<MmsgHdr>,
    len: c_unsigned,
    flags: c_int,
) -> Result<SyscallResult, Errno> {
    if flags & !SUPPORTED_FLAGS != 0 {
        return Err(Errno::EINVAL);
    }

    let file = {
        let process = current.process();
        let fd_table = process.fd_table().lock();
        fd_table.get(fd)?.clone()
    };

    let len = min(len as usize, IOV_MAX);
    let mut sent = 0;
    while sent < len {
        let msg = msgs.add(sent)?;
        let mut entry = msg.read()?;
        let n = match do_sendmsg(current, &file, &entry.msg_hdr, flags) {
            Ok(n) => n,
            Err(_) if sent > 0 => break,
            Err(err) => return Err(err),
        };

        entry.msg_len = n as c_unsigned;
        msg.write(&entry)?;
        sent += 1;
    }

    Ok(SyscallResult::Done(sent as c_long))
}
