use alloc::vec::Vec;
use core::ffi::CStr;

use ftl_types::thread::ExitReason;

use super::SyscallResult;
use crate::thread::Thread;
use crate::types::errno::Errno;
use crate::vfs::INode;
use crate::wait_queue::Sleep;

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

    exec_path(current, path, &argv_vec, &envp_vec, 0)?;
    Ok(SyscallResult::Exit(ExitReason::Success))
}

const MAX_SHEBANG_DEPTH: usize = 5;
const MAX_SHEBANG_LEN: usize = 256;

fn exec_path(
    current: &Thread,
    path: &[u8],
    argv: &[&[u8]],
    envp: &[&[u8]],
    depth: usize,
) -> Result<(), Errno> {
    let process = current.process();
    let pnode = process.lookup_path(path, None)?;

    // Is it a regular file?
    let INode::File(file) = pnode.inode() else {
        return Err(Errno::EACCES);
    };

    // Is the file executable?
    let stat = file.stat()?;
    if stat.st_mode & 0o100 == 0 {
        return Err(Errno::EACCES);
    }

    // Read first MAX_SHEBANG_LEN bytes to detemrine the executable format.
    let mut buf = [0u8; MAX_SHEBANG_LEN];
    let mut offset = 0;
    let len = file.read(&mut buf, &mut offset, false, Sleep::Uninterruptible)?;

    // Try parsing as a shebang.
    let Some(shebang) = Shebang::parse(&buf[..len])? else {
        // Not a shebang. Execute the file directly.
        return process.exec(current, file.clone(), argv, envp);
    };

    if depth >= MAX_SHEBANG_DEPTH {
        return Err(Errno::ELOOP);
    }

    // Use the executable specified in the shebang.
    let new_argv = shebang.argv(path, argv);
    exec_path(current, shebang.interp, &new_argv, envp, depth + 1)
}

struct Shebang<'a> {
    interp: &'a [u8],
    arg: &'a [u8],
}

impl<'a> Shebang<'a> {
    fn parse(file_start: &'a [u8]) -> Result<Option<Self>, Errno> {
        let Some(rest) = file_start.strip_prefix(b"#!") else {
            return Ok(None);
        };

        // Extract the first line.
        let line = first_line(rest).trim_ascii();
        if line.is_empty() {
            return Err(Errno::ENOEXEC);
        }

        let (interp, arg) = split_first_word(line);
        Ok(Some(Shebang { interp, arg }))
    }

    fn argv<'b>(&self, path: &'b [u8], argv: &[&'b [u8]]) -> Vec<&'b [u8]>
    where
        'a: 'b,
    {
        let mut new_argv = Vec::new();

        new_argv.push(self.interp);

        if !self.arg.is_empty() {
            new_argv.push(self.arg);
        }

        new_argv.push(path);
        new_argv.extend_from_slice(&argv[1..]);
        new_argv
    }
}

fn first_line(bytes: &[u8]) -> &[u8] {
    let mut end = 0;
    while end < bytes.len() && bytes[end] != b'\n' {
        end += 1;
    }

    &bytes[..end]
}

fn split_first_word(bytes: &[u8]) -> (&[u8], &[u8]) {
    let mut end = 0;
    while end < bytes.len() && !bytes[end].is_ascii_whitespace() {
        end += 1;
    }

    (&bytes[..end], bytes[end..].trim_ascii())
}
