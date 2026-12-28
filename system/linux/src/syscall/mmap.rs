use alloc::sync::Arc;

use super::SyscallResult;
use crate::futex::FutexTable;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::c_long;
use crate::types::errno::Errno;
use crate::types::sys::mman::MAP_ANONYMOUS;
use crate::types::sys::mman::MAP_FIXED;
use crate::types::sys::mman::MAP_SHARED;
use crate::vm::MapType;

pub fn sys_mmap(
    current: &Thread,
    addr: usize,
    len: usize,
    prot: c_int,
    flags: c_int,
    fd: c_int,
    offset: i64,
) -> Result<SyscallResult, Errno> {
    let fixed = flags & MAP_FIXED != 0;
    let addr = if flags & MAP_ANONYMOUS != 0 {
        let map_type = if flags & MAP_SHARED != 0 {
            MapType::Shared {
                futexes: Arc::new(FutexTable::new()),
            }
        } else {
            MapType::Private
        };

        current
            .vm()
            .mmap_anonymous(addr, len, prot, fixed, map_type)?
    } else {
        let file = {
            let process = current.process();
            let fd_table = process.fd_table().lock();
            fd_table.get(fd)?.file().clone()
        };

        let Ok(offset) = usize::try_from(offset) else {
            return Err(Errno::EINVAL);
        };

        current
            .vm()
            .mmap_file(addr, len, prot, fixed, file, offset)?
    };

    Ok(SyscallResult::Done(addr as c_long))
}
