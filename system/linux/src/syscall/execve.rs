use alloc::vec::Vec;
use core::ffi::CStr;

use ftl_types::thread::ExitReason;

use super::SyscallResult;
use crate::thread::Thread;
use crate::types::errno::Errno;
use crate::vfs::INode;

fn read_strings<'a>(array: *const *const u8) -> Vec<&'a [u8]> {
    let mut strings = Vec::new();
    if !array.is_null() {
        for i in 0.. {
            let ptr = unsafe { *array.add(i) };
            if ptr.is_null() {
                break;
            }

            let s = unsafe { CStr::from_ptr(ptr.cast()) };
            strings.push(s.to_bytes());
        }
    }

    strings
}

pub fn sys_execve(
    current: &Thread,
    path: *const u8,
    argv: *const *const u8,
    envp: *const *const u8,
) -> Result<SyscallResult, Errno> {
    let argv_vec = read_strings(argv);
    let envp_vec = read_strings(envp);

    if argv_vec.is_empty() {
        return Err(Errno::EINVAL);
    }

    if path.is_null() {
        return Err(Errno::EFAULT);
    }
    let path = unsafe { CStr::from_ptr(path.cast()) }.to_bytes();

    if path.is_empty() {
        return Err(Errno::ENOENT);
    }

    let process = current.process();
    let pnode = process.lookup_path(path, None)?;
    let INode::File(elf_file) = pnode.inode() else {
        return Err(Errno::EACCES);
    };

    // Is the file executable?
    let stat = elf_file.stat()?;
    if stat.st_mode & 0o100 == 0 {
        return Err(Errno::EACCES);
    }

    process.exec(current, elf_file.clone(), &argv_vec, &envp_vec)?;
    Ok(SyscallResult::Exit(ExitReason::Success))
}
