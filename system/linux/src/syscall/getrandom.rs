use super::SyscallResult;
use crate::thread::Thread;
use crate::types::c_long;
use crate::types::c_unsigned;
use crate::types::errno::Errno;
use crate::types::size_t;
use crate::user::UserBufMut;

pub fn sys_getrandom(
    _current: &Thread,
    buf: usize,
    size: size_t,
    _flags: c_unsigned,
) -> Result<SyscallResult, Errno> {
    // TODO: support flags.
    let mut buf = UserBufMut::new_user(buf, size)?;
    let n = crate::random::read_into(&mut buf)?;
    Ok(SyscallResult::Done(n as c_long))
}
