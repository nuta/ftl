use core::cmp::min;
use core::mem::MaybeUninit;

use ftl_utils::uninit_buf::UninitBuf;

use super::SyscallResult;
use crate::open_file::OpenFile;
use crate::open_file::RwFlags;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::c_long;
use crate::types::errno::Errno;
use crate::types::off_t;
use crate::types::size_t;
use crate::types::unistd::SEEK_CUR;
use crate::types::unistd::SEEK_SET;
use crate::user::UserBuf;
use crate::user::UserBufMut;
use crate::user::UserPtr;
use crate::vfs::Context;

const CHUNK_SIZE: usize = 16 * 1024;

pub fn sys_sendfile(
    current: &Thread,
    out_fd: c_int,
    in_fd: c_int,
    offset: UserPtr<off_t>,
    count: size_t,
) -> Result<SyscallResult, Errno> {
    let process = current.process();
    let (out_file, in_file) = {
        let fd_table = process.fd_table().lock();
        let out_file = fd_table.get(out_fd)?.clone();
        let in_file = fd_table.get(in_fd)?.clone();
        (out_file, in_file)
    };

    let start = if offset.is_null() {
        if !in_file.is_seekable() {
            return Err(Errno::EINVAL);
        }

        // Behave like read(2): start from the current position, and advance it
        // when the operation completes.
        in_file.seek(0, SEEK_CUR)?
    } else {
        // Behave like pread(2): start from the given offset, and do not change
        // the current position.
        offset.read()?
    };

    let Ok(start) = usize::try_from(start) else {
        return Err(Errno::EINVAL);
    };

    let ctx = Context::from_thread(current, &process);
    let total = do_sendfile(ctx, &out_file, &in_file, start, count)?;

    let Ok(end) = off_t::try_from(start + total) else {
        return Err(Errno::EINVAL);
    };

    if offset.is_null() {
        in_file.seek(end, SEEK_SET)?;
    } else {
        offset.write(&end)?;
    }

    Ok(SyscallResult::Done(total as c_long))
}

fn do_sendfile(
    ctx: Context<'_>,
    out_file: &OpenFile,
    in_file: &OpenFile,
    start: usize,
    count: usize,
) -> Result<usize, Errno> {
    let mut chunk = [MaybeUninit::<u8>::uninit(); CHUNK_SIZE];
    let mut total = 0;
    while total < count {
        let len = min(count - total, CHUNK_SIZE);
        let mut buf = UninitBuf::new(&mut chunk[..len]);
        let mut dst = UserBufMut::Uninit(buf.cursor());
        match in_file.pread(ctx, &mut dst, start + total, RwFlags::empty()) {
            Ok(_) => {}
            Err(_) if total > 0 => break,
            Err(error) => return Err(error),
        }

        let filled = buf.filled();
        if filled.is_empty() {
            break;
        }

        let mut src = UserBuf::from_slice(filled);
        let written = match out_file.write(ctx, &mut src, RwFlags::empty()) {
            Ok(n) => n,
            Err(_) if total > 0 => break,
            Err(error) => return Err(error),
        };

        total += written;
        if written < len {
            break;
        }
    }

    Ok(total)
}
