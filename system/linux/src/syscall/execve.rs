use alloc::vec::Vec;

use ftl_types::thread::ExitReason;

use super::SyscallResult;
use crate::thread::Thread;
use crate::types::errno::Errno;
use crate::user::UserBufMut;
use crate::user::UserCStr;
use crate::user::UserPtr;
use crate::vfs::Context;
use crate::vfs::INode;

/// The maximum length of each argv/envp string (including NUL).
const MAX_ARG_STRLEN: usize = 16 * 1024;

/// Reads a NULL-terminated array of strings.
fn read_strings(array: UserPtr<usize>) -> Result<Vec<Vec<u8>>, Errno> {
    let mut strings = Vec::new();
    if array.is_null() {
        return Ok(strings);
    }

    for i in 0.. {
        let addr = array.add(i)?.read()?;
        if addr == 0 {
            break;
        }

        let s = UserCStr::new(addr).read(MAX_ARG_STRLEN - 1)?;
        if strings.try_reserve(1).is_err() {
            return Err(Errno::ENOMEM);
        }

        strings.push(s);
    }

    Ok(strings)
}

/// Converts `Vec<Vec<u8>>` into `Vec<&[u8]>`.
fn as_slices(strings: &[Vec<u8>]) -> Result<Vec<&[u8]>, Errno> {
    let mut slices = Vec::new();
    if slices.try_reserve_exact(strings.len()).is_err() {
        return Err(Errno::ENOMEM);
    }

    for string in strings {
        slices.push(string.as_slice());
    }

    Ok(slices)
}

pub fn sys_execve(
    current: &Thread,
    path: UserCStr,
    argv: UserPtr<usize>,
    envp: UserPtr<usize>,
) -> Result<SyscallResult, Errno> {
    let argv = read_strings(argv)?;
    let envp = read_strings(envp)?;
    if argv.is_empty() {
        return Err(Errno::EINVAL);
    }

    let path = path.read_path()?;
    if path.is_empty() {
        return Err(Errno::ENOENT);
    }

    let argv = as_slices(&argv)?;
    let envp = as_slices(&envp)?;
    exec_path(current, &path, &path, &argv, &envp, 0)?;
    Ok(SyscallResult::Exit(ExitReason::Success))
}

const MAX_SHEBANG_DEPTH: usize = 5;
const MAX_SHEBANG_LEN: usize = 256;

fn exec_path(
    current: &Thread,
    path: &[u8],
    execfn: &[u8],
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
    let mut user_buf = UserBufMut::from_slice(&mut buf);
    let ctx = Context::from_thread(current, &process);
    let len = file.read(ctx, &mut user_buf, &mut offset, false)?;

    // Try parsing as a shebang.
    let Some(shebang) = Shebang::parse(&buf[..len])? else {
        // Not a shebang. Execute the file directly.
        return process.exec(current, file.clone(), pnode.clone(), execfn, argv, envp);
    };

    if depth >= MAX_SHEBANG_DEPTH {
        return Err(Errno::ELOOP);
    }

    // Use the executable specified in the shebang.
    let new_argv = shebang.argv(path, argv);
    exec_path(current, shebang.interp, execfn, &new_argv, envp, depth + 1)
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
