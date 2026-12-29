mod accept;
mod accept4;
mod access;
mod arch_prctl;
mod bind;
mod brk;
mod capget;
mod chdir;
mod chmod;
mod chown;
mod clock_getres;
mod clock_gettime;
mod clock_nanosleep;
mod clone;
mod close;
mod connect;
mod creat;
mod dup;
mod dup2;
mod dup3;
mod epoll_create;
mod epoll_create1;
mod epoll_ctl;
mod epoll_pwait;
mod epoll_pwait2;
mod epoll_wait;
mod eventfd;
mod eventfd2;
mod execve;
mod exit;
mod exit_group;
mod faccessat;
mod faccessat2;
mod fadvise64;
mod fallocate;
mod fchdir;
mod fchmod;
mod fchmodat;
mod fchown;
mod fchownat;
mod fcntl;
mod flock;
mod fork;
mod fstat;
mod fstatfs;
mod fsync;
mod ftruncate;
mod futex;
mod futimesat;
mod getcpu;
mod getcwd;
mod getdents;
mod getdents64;
mod getegid;
mod geteuid;
mod getgid;
mod getgroups;
mod getpeername;
mod getpgid;
mod getpid;
mod getppid;
mod getpriority;
mod getrandom;
mod getresgid;
mod getresuid;
mod getrlimit;
mod getrusage;
mod getsockname;
mod getsockopt;
mod gettid;
mod gettimeofday;
mod getuid;
mod ioctl;
mod kill;
mod lchown;
mod link;
mod linkat;
mod listen;
mod lseek;
mod lstat;
mod madvise;
mod mkdir;
mod mkdirat;
mod mmap;
mod mprotect;
mod munmap;
mod nanosleep;
mod newfstatat;
mod open;
mod openat;
mod pause;
mod pipe;
mod pipe2;
mod poll;
mod ppoll;
mod prctl;
mod pread64;
mod preadv;
mod preadv2;
mod prlimit64;
mod pselect6;
mod pwrite64;
mod pwritev;
mod pwritev2;
mod read;
mod readlink;
mod readlinkat;
mod readv;
mod recvfrom;
mod recvmsg;
mod rename;
mod renameat;
mod renameat2;
mod rmdir;
mod rt_sigaction;
mod rt_sigprocmask;
mod rt_sigreturn;
mod rt_sigsuspend;
mod sched_getaffinity;
mod sched_yield;
mod select;
mod sendfile;
mod sendmmsg;
mod sendmsg;
mod sendto;
mod set_robust_list;
mod set_tid_address;
mod setgid;
mod setgroups;
mod setresgid;
mod setresuid;
mod setsid;
mod setsockopt;
mod setuid;
mod shutdown;
mod sigaltstack;
mod socket;
mod socketpair;
mod splice;
mod stat;
mod statfs;
mod statx;
mod symlink;
mod symlinkat;
mod sync;
mod sysinfo;
mod tgkill;
mod time;
mod tkill;
mod truncate;
mod umask;
mod uname;
mod unlink;
mod unlinkat;
mod utime;
mod utimensat;
mod utimes;
mod wait4;
mod write;
mod writev;

use ftl::warn;
use ftl_types::thread::ExitReason;
use ftl_types::thread::FaultFrame;

use self::accept::sys_accept;
use self::accept4::sys_accept4;
use self::access::sys_access;
use self::arch_prctl::sys_arch_prctl;
use self::bind::sys_bind;
use self::brk::sys_brk;
use self::capget::sys_capget;
use self::chdir::sys_chdir;
use self::chmod::sys_chmod;
use self::chown::sys_chown;
use self::clock_getres::sys_clock_getres;
use self::clock_gettime::sys_clock_gettime;
use self::clock_nanosleep::sys_clock_nanosleep;
use self::clone::sys_clone;
use self::close::sys_close;
use self::connect::sys_connect;
use self::creat::sys_creat;
use self::dup::sys_dup;
use self::dup2::sys_dup2;
use self::dup3::sys_dup3;
use self::epoll_create::sys_epoll_create;
use self::epoll_create1::sys_epoll_create1;
use self::epoll_ctl::sys_epoll_ctl;
use self::epoll_pwait::sys_epoll_pwait;
use self::epoll_pwait2::sys_epoll_pwait2;
use self::epoll_wait::sys_epoll_wait;
use self::eventfd::sys_eventfd;
use self::eventfd2::sys_eventfd2;
use self::execve::sys_execve;
use self::exit::sys_exit;
use self::exit_group::sys_exit_group;
use self::faccessat::sys_faccessat;
use self::faccessat2::sys_faccessat2;
use self::fadvise64::sys_fadvise64;
use self::fallocate::sys_fallocate;
use self::fchdir::sys_fchdir;
use self::fchmod::sys_fchmod;
use self::fchmodat::sys_fchmodat;
use self::fchown::sys_fchown;
use self::fchownat::sys_fchownat;
use self::fcntl::sys_fcntl;
use self::flock::sys_flock;
use self::fork::sys_fork;
use self::fork::sys_vfork;
use self::fstat::sys_fstat;
use self::fstatfs::sys_fstatfs;
use self::fsync::sys_fsync;
use self::ftruncate::sys_ftruncate;
use self::futex::sys_futex;
use self::futimesat::sys_futimesat;
use self::getcpu::sys_getcpu;
use self::getcwd::sys_getcwd;
use self::getdents::sys_getdents;
use self::getdents64::sys_getdents64;
use self::getegid::sys_getegid;
use self::geteuid::sys_geteuid;
use self::getgid::sys_getgid;
use self::getgroups::sys_getgroups;
use self::getpeername::sys_getpeername;
use self::getpgid::sys_getpgid;
use self::getpid::sys_getpid;
use self::getppid::sys_getppid;
use self::getpriority::sys_getpriority;
use self::getrandom::sys_getrandom;
use self::getresgid::sys_getresgid;
use self::getresuid::sys_getresuid;
use self::getrlimit::sys_getrlimit;
use self::getrusage::sys_getrusage;
use self::getsockname::sys_getsockname;
use self::getsockopt::sys_getsockopt;
use self::gettid::sys_gettid;
use self::gettimeofday::sys_gettimeofday;
use self::getuid::sys_getuid;
use self::ioctl::sys_ioctl;
use self::kill::sys_kill;
use self::lchown::sys_lchown;
use self::link::sys_link;
use self::linkat::sys_linkat;
use self::listen::sys_listen;
use self::lseek::sys_lseek;
use self::lstat::sys_lstat;
use self::madvise::sys_madvise;
use self::mkdir::sys_mkdir;
use self::mkdirat::sys_mkdirat;
use self::mmap::sys_mmap;
use self::mprotect::sys_mprotect;
use self::munmap::sys_munmap;
use self::nanosleep::sys_nanosleep;
use self::newfstatat::sys_newfstatat;
use self::open::sys_open;
use self::openat::sys_openat;
use self::pause::sys_pause;
use self::pipe::sys_pipe;
use self::pipe2::sys_pipe2;
use self::poll::sys_poll;
use self::ppoll::sys_ppoll;
use self::prctl::sys_prctl;
use self::pread64::sys_pread64;
use self::preadv::sys_preadv;
use self::preadv2::sys_preadv2;
use self::prlimit64::sys_prlimit64;
use self::pselect6::sys_pselect6;
use self::pwrite64::sys_pwrite64;
use self::pwritev::sys_pwritev;
use self::pwritev2::sys_pwritev2;
use self::read::sys_read;
use self::readlink::sys_readlink;
use self::readlinkat::sys_readlinkat;
use self::readv::sys_readv;
use self::recvfrom::sys_recvfrom;
use self::recvmsg::sys_recvmsg;
use self::rename::sys_rename;
use self::renameat::sys_renameat;
use self::renameat2::sys_renameat2;
use self::rmdir::sys_rmdir;
use self::rt_sigaction::sys_rt_sigaction;
use self::rt_sigprocmask::sys_rt_sigprocmask;
use self::rt_sigreturn::sys_rt_sigreturn;
use self::rt_sigsuspend::sys_rt_sigsuspend;
use self::sched_getaffinity::sys_sched_getaffinity;
use self::sched_yield::sys_sched_yield;
use self::select::sys_select;
use self::sendfile::sys_sendfile;
use self::sendmmsg::sys_sendmmsg;
use self::sendmsg::sys_sendmsg;
use self::sendto::sys_sendto;
use self::set_robust_list::sys_set_robust_list;
use self::set_tid_address::sys_set_tid_address;
use self::setgid::sys_setgid;
use self::setgroups::sys_setgroups;
use self::setresgid::sys_setresgid;
use self::setresuid::sys_setresuid;
use self::setsid::sys_setsid;
use self::setsockopt::sys_setsockopt;
use self::setuid::sys_setuid;
use self::shutdown::sys_shutdown;
use self::sigaltstack::sys_sigaltstack;
use self::socket::sys_socket;
use self::socketpair::sys_socketpair;
use self::splice::sys_splice;
use self::stat::sys_stat;
use self::statfs::sys_statfs;
use self::statx::sys_statx;
use self::symlink::sys_symlink;
use self::symlinkat::sys_symlinkat;
use self::sync::sys_sync;
use self::sysinfo::sys_sysinfo;
use self::tgkill::sys_tgkill;
use self::time::sys_time;
use self::tkill::sys_tkill;
use self::truncate::sys_truncate;
use self::umask::sys_umask;
use self::uname::sys_uname;
use self::unlink::sys_unlink;
use self::unlinkat::sys_unlinkat;
use self::utime::sys_utime;
use self::utimensat::sys_utimensat;
use self::utimes::sys_utimes;
use self::wait4::sys_wait4;
use self::write::sys_write;
use self::writev::sys_writev;
use crate::arch::SyscallFrame;
use crate::arch::UserContext;
use crate::process::ExitStatus;
use crate::signal::SignalDelivery;
use crate::thread::Interrupt;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::c_long;
use crate::types::c_ulong;
use crate::types::c_unsigned;
use crate::types::c_void;
use crate::types::errno::Errno;
use crate::types::off_t;
use crate::types::sys::poll::nfds_t;
use crate::types::sys::syscall::SYS_ACCEPT;
use crate::types::sys::syscall::SYS_ACCEPT4;
use crate::types::sys::syscall::SYS_ACCESS;
use crate::types::sys::syscall::SYS_ARCH_PRCTL;
use crate::types::sys::syscall::SYS_BIND;
use crate::types::sys::syscall::SYS_BRK;
use crate::types::sys::syscall::SYS_CAPGET;
use crate::types::sys::syscall::SYS_CHDIR;
use crate::types::sys::syscall::SYS_CHMOD;
use crate::types::sys::syscall::SYS_CHOWN;
use crate::types::sys::syscall::SYS_CLOCK_GETRES;
use crate::types::sys::syscall::SYS_CLOCK_GETTIME;
use crate::types::sys::syscall::SYS_CLOCK_NANOSLEEP;
use crate::types::sys::syscall::SYS_CLONE;
use crate::types::sys::syscall::SYS_CLOSE;
use crate::types::sys::syscall::SYS_CONNECT;
use crate::types::sys::syscall::SYS_CREAT;
use crate::types::sys::syscall::SYS_DUP;
use crate::types::sys::syscall::SYS_DUP2;
use crate::types::sys::syscall::SYS_DUP3;
use crate::types::sys::syscall::SYS_EPOLL_CREATE;
use crate::types::sys::syscall::SYS_EPOLL_CREATE1;
use crate::types::sys::syscall::SYS_EPOLL_CTL;
use crate::types::sys::syscall::SYS_EPOLL_PWAIT;
use crate::types::sys::syscall::SYS_EPOLL_PWAIT2;
use crate::types::sys::syscall::SYS_EPOLL_WAIT;
use crate::types::sys::syscall::SYS_EVENTFD;
use crate::types::sys::syscall::SYS_EVENTFD2;
use crate::types::sys::syscall::SYS_EXECVE;
use crate::types::sys::syscall::SYS_EXIT;
use crate::types::sys::syscall::SYS_EXIT_GROUP;
use crate::types::sys::syscall::SYS_FACCESSAT;
use crate::types::sys::syscall::SYS_FACCESSAT2;
use crate::types::sys::syscall::SYS_FADVISE64;
use crate::types::sys::syscall::SYS_FALLOCATE;
use crate::types::sys::syscall::SYS_FCHDIR;
use crate::types::sys::syscall::SYS_FCHMOD;
use crate::types::sys::syscall::SYS_FCHMODAT;
use crate::types::sys::syscall::SYS_FCHOWN;
use crate::types::sys::syscall::SYS_FCHOWNAT;
use crate::types::sys::syscall::SYS_FCNTL;
use crate::types::sys::syscall::SYS_FDATASYNC;
use crate::types::sys::syscall::SYS_FGETXATTR;
use crate::types::sys::syscall::SYS_FLISTXATTR;
use crate::types::sys::syscall::SYS_FLOCK;
use crate::types::sys::syscall::SYS_FORK;
use crate::types::sys::syscall::SYS_FREMOVEXATTR;
use crate::types::sys::syscall::SYS_FSETXATTR;
use crate::types::sys::syscall::SYS_FSTAT;
use crate::types::sys::syscall::SYS_FSTATFS;
use crate::types::sys::syscall::SYS_FSYNC;
use crate::types::sys::syscall::SYS_FTRUNCATE;
use crate::types::sys::syscall::SYS_FUTEX;
use crate::types::sys::syscall::SYS_FUTIMESAT;
use crate::types::sys::syscall::SYS_GETCPU;
use crate::types::sys::syscall::SYS_GETCWD;
use crate::types::sys::syscall::SYS_GETDENTS;
use crate::types::sys::syscall::SYS_GETDENTS64;
use crate::types::sys::syscall::SYS_GETEGID;
use crate::types::sys::syscall::SYS_GETEUID;
use crate::types::sys::syscall::SYS_GETGID;
use crate::types::sys::syscall::SYS_GETGROUPS;
use crate::types::sys::syscall::SYS_GETPEERNAME;
use crate::types::sys::syscall::SYS_GETPGID;
use crate::types::sys::syscall::SYS_GETPID;
use crate::types::sys::syscall::SYS_GETPPID;
use crate::types::sys::syscall::SYS_GETPRIORITY;
use crate::types::sys::syscall::SYS_GETRANDOM;
use crate::types::sys::syscall::SYS_GETRESGID;
use crate::types::sys::syscall::SYS_GETRESUID;
use crate::types::sys::syscall::SYS_GETRLIMIT;
use crate::types::sys::syscall::SYS_GETRUSAGE;
use crate::types::sys::syscall::SYS_GETSOCKNAME;
use crate::types::sys::syscall::SYS_GETSOCKOPT;
use crate::types::sys::syscall::SYS_GETTID;
use crate::types::sys::syscall::SYS_GETTIMEOFDAY;
use crate::types::sys::syscall::SYS_GETUID;
use crate::types::sys::syscall::SYS_GETXATTR;
use crate::types::sys::syscall::SYS_IOCTL;
use crate::types::sys::syscall::SYS_KILL;
use crate::types::sys::syscall::SYS_LCHOWN;
use crate::types::sys::syscall::SYS_LGETXATTR;
use crate::types::sys::syscall::SYS_LINK;
use crate::types::sys::syscall::SYS_LINKAT;
use crate::types::sys::syscall::SYS_LISTEN;
use crate::types::sys::syscall::SYS_LISTXATTR;
use crate::types::sys::syscall::SYS_LLISTXATTR;
use crate::types::sys::syscall::SYS_LREMOVEXATTR;
use crate::types::sys::syscall::SYS_LSEEK;
use crate::types::sys::syscall::SYS_LSETXATTR;
use crate::types::sys::syscall::SYS_LSTAT;
use crate::types::sys::syscall::SYS_MADVISE;
use crate::types::sys::syscall::SYS_MKDIR;
use crate::types::sys::syscall::SYS_MKDIRAT;
use crate::types::sys::syscall::SYS_MMAP;
use crate::types::sys::syscall::SYS_MPROTECT;
use crate::types::sys::syscall::SYS_MUNMAP;
use crate::types::sys::syscall::SYS_NANOSLEEP;
use crate::types::sys::syscall::SYS_NEWFSTATAT;
use crate::types::sys::syscall::SYS_OPEN;
use crate::types::sys::syscall::SYS_OPENAT;
use crate::types::sys::syscall::SYS_PAUSE;
use crate::types::sys::syscall::SYS_PIPE;
use crate::types::sys::syscall::SYS_PIPE2;
use crate::types::sys::syscall::SYS_POLL;
use crate::types::sys::syscall::SYS_PPOLL;
use crate::types::sys::syscall::SYS_PRCTL;
use crate::types::sys::syscall::SYS_PREAD64;
use crate::types::sys::syscall::SYS_PREADV;
use crate::types::sys::syscall::SYS_PREADV2;
use crate::types::sys::syscall::SYS_PRLIMIT64;
use crate::types::sys::syscall::SYS_PSELECT6;
use crate::types::sys::syscall::SYS_PWRITE64;
use crate::types::sys::syscall::SYS_PWRITEV;
use crate::types::sys::syscall::SYS_PWRITEV2;
use crate::types::sys::syscall::SYS_READ;
use crate::types::sys::syscall::SYS_READLINK;
use crate::types::sys::syscall::SYS_READLINKAT;
use crate::types::sys::syscall::SYS_READV;
use crate::types::sys::syscall::SYS_RECVFROM;
use crate::types::sys::syscall::SYS_RECVMSG;
use crate::types::sys::syscall::SYS_REMOVEXATTR;
use crate::types::sys::syscall::SYS_RENAME;
use crate::types::sys::syscall::SYS_RENAMEAT;
use crate::types::sys::syscall::SYS_RENAMEAT2;
use crate::types::sys::syscall::SYS_RMDIR;
use crate::types::sys::syscall::SYS_RT_SIGACTION;
use crate::types::sys::syscall::SYS_RT_SIGPROCMASK;
use crate::types::sys::syscall::SYS_RT_SIGRETURN;
use crate::types::sys::syscall::SYS_RT_SIGSUSPEND;
use crate::types::sys::syscall::SYS_SCHED_GETAFFINITY;
use crate::types::sys::syscall::SYS_SCHED_YIELD;
use crate::types::sys::syscall::SYS_SELECT;
use crate::types::sys::syscall::SYS_SENDFILE;
use crate::types::sys::syscall::SYS_SENDMMSG;
use crate::types::sys::syscall::SYS_SENDMSG;
use crate::types::sys::syscall::SYS_SENDTO;
use crate::types::sys::syscall::SYS_SET_ROBUST_LIST;
use crate::types::sys::syscall::SYS_SET_TID_ADDRESS;
use crate::types::sys::syscall::SYS_SETGID;
use crate::types::sys::syscall::SYS_SETGROUPS;
use crate::types::sys::syscall::SYS_SETRESGID;
use crate::types::sys::syscall::SYS_SETRESUID;
use crate::types::sys::syscall::SYS_SETSID;
use crate::types::sys::syscall::SYS_SETSOCKOPT;
use crate::types::sys::syscall::SYS_SETUID;
use crate::types::sys::syscall::SYS_SETXATTR;
use crate::types::sys::syscall::SYS_SHUTDOWN;
use crate::types::sys::syscall::SYS_SIGALTSTACK;
use crate::types::sys::syscall::SYS_SOCKET;
use crate::types::sys::syscall::SYS_SOCKETPAIR;
use crate::types::sys::syscall::SYS_SPLICE;
use crate::types::sys::syscall::SYS_STAT;
use crate::types::sys::syscall::SYS_STATFS;
use crate::types::sys::syscall::SYS_STATX;
use crate::types::sys::syscall::SYS_SYMLINK;
use crate::types::sys::syscall::SYS_SYMLINKAT;
use crate::types::sys::syscall::SYS_SYNC;
use crate::types::sys::syscall::SYS_SYSINFO;
use crate::types::sys::syscall::SYS_TGKILL;
use crate::types::sys::syscall::SYS_TIME;
use crate::types::sys::syscall::SYS_TKILL;
use crate::types::sys::syscall::SYS_TRUNCATE;
use crate::types::sys::syscall::SYS_UMASK;
use crate::types::sys::syscall::SYS_UNAME;
use crate::types::sys::syscall::SYS_UNLINK;
use crate::types::sys::syscall::SYS_UNLINKAT;
use crate::types::sys::syscall::SYS_UTIME;
use crate::types::sys::syscall::SYS_UTIMENSAT;
use crate::types::sys::syscall::SYS_UTIMES;
use crate::types::sys::syscall::SYS_VFORK;
use crate::types::sys::syscall::SYS_WAIT4;
use crate::types::sys::syscall::SYS_WRITE;
use crate::types::sys::syscall::SYS_WRITEV;
use crate::user::UserCStr;
use crate::user::UserPtr;

pub enum SyscallResult {
    Done(c_long),
    Exit(ExitReason),
    Restore(UserContext),
}

pub extern "C" fn handle_syscall(frame: *mut SyscallFrame) -> *mut SyscallFrame {
    // SAFETY: `syscall_handler` passes its register frame.
    let frame = unsafe { &mut *frame };
    match do_handle_syscall(frame) {
        SyscallResult::Done(_) => frame,
        SyscallResult::Exit(reason) => ftl::thread::exit(reason),
        SyscallResult::Restore(ctx) => ctx.restore(),
    }
}

fn do_handle_syscall(frame: &mut SyscallFrame) -> SyscallResult {
    let nr = frame.nr();
    let arg0 = frame.arg0();
    let arg1 = frame.arg1();
    let arg2 = frame.arg2();

    // SAFETY: The reaper still owns a reference to this thread while executing
    //         this handler.
    let system_sp =
        (frame as *const SyscallFrame).addr() + size_of::<SyscallFrame>() + size_of::<FaultFrame>();
    let current = unsafe { Thread::from_system_sp(system_sp) };

    let result = match nr {
        SYS_WRITE => sys_write(current, arg0 as c_int, arg1, arg2),
        SYS_READ => sys_read(current, arg0 as c_int, arg1, arg2),
        SYS_LSEEK => sys_lseek(current, arg0 as c_int, arg1 as off_t, arg2 as c_int),
        SYS_TRUNCATE => sys_truncate(current, UserCStr::new(arg0), arg1 as off_t),
        SYS_FTRUNCATE => sys_ftruncate(current, arg0 as c_int, arg1 as off_t),
        SYS_FALLOCATE => {
            sys_fallocate(
                current,
                arg0 as c_int,
                arg1 as c_int,
                arg2 as off_t,
                frame.arg3() as off_t,
            )
        }
        SYS_FSYNC => sys_fsync(current, arg0 as c_int),
        SYS_FDATASYNC => sys_fsync(current, arg0 as c_int),
        SYS_FADVISE64 => {
            sys_fadvise64(
                current,
                arg0 as c_int,
                arg1 as off_t,
                arg2 as off_t,
                frame.arg3() as c_int,
            )
        }
        SYS_FLOCK => sys_flock(current, arg0 as c_int, arg1 as c_int),
        SYS_PREAD64 => sys_pread64(current, arg0 as c_int, arg1, arg2, frame.arg3() as off_t),
        SYS_PWRITE64 => sys_pwrite64(current, arg0 as c_int, arg1, arg2, frame.arg3() as off_t),
        SYS_SENDFILE => {
            sys_sendfile(
                current,
                arg0 as c_int,
                arg1 as c_int,
                UserPtr::new(arg2),
                frame.arg3(),
            )
        }
        SYS_SPLICE => sys_splice(current),
        SYS_RECVFROM => {
            sys_recvfrom(
                current,
                arg0 as c_int,
                arg1,
                arg2,
                frame.arg3() as c_int,
                UserPtr::new(frame.arg4()),
                UserPtr::new(frame.arg5()),
            )
        }
        SYS_SENDTO => {
            sys_sendto(
                current,
                arg0 as c_int,
                arg1,
                arg2,
                frame.arg3() as c_int,
                frame.arg4(),
                frame.arg5(),
            )
        }
        SYS_RECVMSG => sys_recvmsg(current, arg0 as c_int, UserPtr::new(arg1), arg2 as c_int),
        SYS_SENDMSG => sys_sendmsg(current, arg0 as c_int, UserPtr::new(arg1), arg2 as c_int),
        SYS_SENDMMSG => {
            sys_sendmmsg(
                current,
                arg0 as c_int,
                UserPtr::new(arg1),
                arg2 as c_unsigned,
                frame.arg3() as c_int,
            )
        }
        SYS_OPEN => sys_open(current, UserCStr::new(arg0), arg1 as c_int, arg2 as u32),
        SYS_CREAT => sys_creat(current, UserCStr::new(arg0), arg1 as u32),
        SYS_ACCESS => sys_access(current, UserCStr::new(arg0), arg1 as c_int),
        SYS_FACCESSAT => sys_faccessat(current, arg0 as c_int, UserCStr::new(arg1), arg2 as c_int),
        SYS_FACCESSAT2 => {
            sys_faccessat2(
                current,
                arg0 as c_int,
                UserCStr::new(arg1),
                arg2 as c_int,
                frame.arg3() as c_int,
            )
        }
        SYS_IOCTL => sys_ioctl(current, arg0 as c_int, arg1 as c_ulong, arg2),
        SYS_OPENAT => {
            sys_openat(
                current,
                arg0 as c_int,
                UserCStr::new(arg1),
                arg2 as c_int,
                frame.arg3() as u32,
            )
        }
        SYS_MKDIR => sys_mkdir(current, UserCStr::new(arg0), arg1 as u32),
        SYS_MKDIRAT => sys_mkdirat(current, arg0 as c_int, UserCStr::new(arg1), arg2 as u32),
        SYS_RMDIR => sys_rmdir(current, UserCStr::new(arg0)),
        SYS_UNLINK => sys_unlink(current, UserCStr::new(arg0)),
        SYS_UNLINKAT => sys_unlinkat(current, arg0 as c_int, UserCStr::new(arg1), arg2 as c_int),
        SYS_LINK => sys_link(current, UserCStr::new(arg0), UserCStr::new(arg1)),
        SYS_SYMLINK => sys_symlink(current, UserCStr::new(arg0), UserCStr::new(arg1)),
        SYS_SYMLINKAT => {
            sys_symlinkat(
                current,
                UserCStr::new(arg0),
                arg1 as c_int,
                UserCStr::new(arg2),
            )
        }
        SYS_RENAME => sys_rename(current, UserCStr::new(arg0), UserCStr::new(arg1)),
        SYS_RENAMEAT => {
            sys_renameat(
                current,
                arg0 as c_int,
                UserCStr::new(arg1),
                arg2 as c_int,
                UserCStr::new(frame.arg3()),
            )
        }
        SYS_RENAMEAT2 => {
            sys_renameat2(
                current,
                arg0 as c_int,
                UserCStr::new(arg1),
                arg2 as c_int,
                UserCStr::new(frame.arg3()),
                frame.arg4() as c_unsigned,
            )
        }
        SYS_LINKAT => {
            sys_linkat(
                current,
                arg0 as c_int,
                UserCStr::new(arg1),
                arg2 as c_int,
                UserCStr::new(frame.arg3()),
                frame.arg4() as c_int,
            )
        }
        SYS_CHMOD => sys_chmod(current, UserCStr::new(arg0), arg1 as u32),
        SYS_FCHMOD => sys_fchmod(current, arg0 as c_int, arg1 as u32),
        SYS_FCHMODAT => sys_fchmodat(current, arg0 as c_int, UserCStr::new(arg1), arg2 as u32),
        SYS_CHOWN => sys_chown(current, UserCStr::new(arg0), arg1 as u32, arg2 as u32),
        SYS_FCHOWN => sys_fchown(current, arg0 as c_int, arg1 as u32, arg2 as u32),
        SYS_LCHOWN => sys_lchown(current, UserCStr::new(arg0), arg1 as u32, arg2 as u32),
        SYS_FCHOWNAT => {
            sys_fchownat(
                current,
                arg0 as c_int,
                UserCStr::new(arg1),
                arg2 as u32,
                frame.arg3() as u32,
                frame.arg4() as c_int,
            )
        }
        SYS_UTIMENSAT => {
            sys_utimensat(
                current,
                arg0 as c_int,
                UserCStr::new(arg1),
                UserPtr::new(arg2),
                frame.arg3() as c_int,
            )
        }
        SYS_UTIME => sys_utime(current, UserCStr::new(arg0), UserPtr::new(arg1)),
        SYS_UTIMES => sys_utimes(current, UserCStr::new(arg0), UserPtr::new(arg1)),
        SYS_FUTIMESAT => {
            sys_futimesat(
                current,
                arg0 as c_int,
                UserCStr::new(arg1),
                UserPtr::new(arg2),
            )
        }
        SYS_STAT => sys_stat(current, UserCStr::new(arg0), UserPtr::new(arg1)),
        SYS_FSTAT => sys_fstat(current, arg0 as c_int, UserPtr::new(arg1)),
        SYS_STATFS => sys_statfs(current, UserCStr::new(arg0), UserPtr::new(arg1)),
        SYS_FSTATFS => sys_fstatfs(current, arg0 as c_int, UserPtr::new(arg1)),
        SYS_LSTAT => sys_lstat(current, UserCStr::new(arg0), UserPtr::new(arg1)),
        SYS_NEWFSTATAT => {
            sys_newfstatat(
                current,
                arg0 as c_int,
                UserCStr::new(arg1),
                UserPtr::new(arg2),
                frame.arg3() as c_int,
            )
        }
        SYS_STATX => {
            sys_statx(
                current,
                arg0 as c_int,
                UserCStr::new(arg1),
                arg2 as c_int,
                UserPtr::new(frame.arg4()),
            )
        }
        SYS_READLINK => sys_readlink(current, UserCStr::new(arg0), arg1, arg2),
        SYS_READLINKAT => {
            sys_readlinkat(
                current,
                arg0 as c_int,
                UserCStr::new(arg1),
                arg2,
                frame.arg3(),
            )
        }
        SYS_CLOSE => sys_close(current, arg0 as c_int),
        SYS_CHDIR => sys_chdir(current, UserCStr::new(arg0)),
        SYS_FCHDIR => sys_fchdir(current, arg0 as c_int),
        SYS_GETCWD => sys_getcwd(current, arg0, arg1),
        SYS_GETDENTS => sys_getdents(current, arg0 as c_int, arg1, arg2),
        SYS_GETDENTS64 => sys_getdents64(current, arg0 as c_int, arg1, arg2),
        SYS_DUP => sys_dup(current, arg0 as c_int),
        SYS_DUP2 => sys_dup2(current, arg0 as c_int, arg1 as c_int),
        SYS_DUP3 => sys_dup3(current, arg0 as c_int, arg1 as c_int, arg2 as c_int),
        SYS_EPOLL_CREATE => sys_epoll_create(current, arg0 as c_int),
        SYS_EPOLL_CREATE1 => sys_epoll_create1(current, arg0 as c_int),
        SYS_EPOLL_CTL => {
            sys_epoll_ctl(
                current,
                arg0 as c_int,
                arg1 as c_int,
                arg2 as c_int,
                UserPtr::new(frame.arg3()),
            )
        }
        SYS_EPOLL_WAIT => {
            sys_epoll_wait(
                current,
                arg0 as c_int,
                arg1,
                arg2 as c_int,
                frame.arg3() as c_int,
            )
        }
        SYS_EPOLL_PWAIT => {
            sys_epoll_pwait(
                current,
                arg0 as c_int,
                arg1,
                arg2 as c_int,
                frame.arg3() as c_int,
                frame.arg4() as *const c_void,
            )
        }
        SYS_EPOLL_PWAIT2 => {
            sys_epoll_pwait2(
                current,
                arg0 as c_int,
                arg1,
                arg2 as c_int,
                UserPtr::new(frame.arg3()),
                frame.arg4() as *const c_void,
            )
        }
        SYS_EVENTFD => sys_eventfd(current, arg0 as c_unsigned),
        SYS_EVENTFD2 => sys_eventfd2(current, arg0 as c_unsigned, arg1 as c_int),
        SYS_BRK => sys_brk(current, arg0),
        SYS_MMAP => {
            sys_mmap(
                current,
                arg0,
                arg1,
                arg2 as c_int,
                frame.arg3() as c_int,
                frame.arg4() as c_int,
                frame.arg5() as i64,
            )
        }
        SYS_MPROTECT => sys_mprotect(current, arg0, arg1, arg2 as c_int),
        SYS_MUNMAP => sys_munmap(current, arg0, arg1),
        SYS_MADVISE => sys_madvise(current, arg0, arg1, arg2 as c_int),
        SYS_PIPE => sys_pipe(current, UserPtr::new(arg0)),
        SYS_PIPE2 => sys_pipe2(current, UserPtr::new(arg0), arg1 as c_int),
        SYS_POLL => sys_poll(current, arg0, arg1 as nfds_t, arg2 as c_int),
        SYS_PPOLL => sys_ppoll(current, arg0, arg1 as nfds_t, UserPtr::new(arg2)),
        SYS_PSELECT6 => {
            sys_pselect6(
                current,
                arg0 as c_int,
                arg1,
                arg2,
                frame.arg3(),
                UserPtr::new(frame.arg4()),
            )
        }
        SYS_SELECT => {
            sys_select(
                current,
                arg0 as c_int,
                arg1,
                arg2,
                frame.arg3(),
                UserPtr::new(frame.arg4()),
            )
        }
        SYS_READV => sys_readv(current, arg0 as c_int, arg1, arg2 as c_int),
        SYS_WRITEV => sys_writev(current, arg0 as c_int, arg1, arg2 as c_int),
        SYS_PREADV => {
            sys_preadv(
                current,
                arg0 as c_int,
                arg1,
                arg2 as c_int,
                frame.arg3() as off_t,
            )
        }
        SYS_PWRITEV => {
            sys_pwritev(
                current,
                arg0 as c_int,
                arg1,
                arg2 as c_int,
                frame.arg3() as off_t,
            )
        }
        // The 5th argument is the upper half of the offset. It is unused in 64-bit.
        SYS_PREADV2 => {
            sys_preadv2(
                current,
                arg0 as c_int,
                arg1,
                arg2 as c_int,
                frame.arg3() as off_t,
                frame.arg5() as c_int,
            )
        }
        SYS_PWRITEV2 => {
            sys_pwritev2(
                current,
                arg0 as c_int,
                arg1,
                arg2 as c_int,
                frame.arg3() as off_t,
                frame.arg5() as c_int,
            )
        }
        SYS_CLONE => {
            // The order is arch-dependent for historical reasons. Fun trivia!
            #[cfg(target_arch = "x86_64")]
            let (child_tid, tls) = (frame.arg3(), frame.arg4());
            #[cfg(target_arch = "aarch64")]
            let (tls, child_tid) = (frame.arg3(), frame.arg4());

            sys_clone(
                current,
                frame,
                arg0 as c_ulong,
                arg1,
                UserPtr::new(arg2),
                UserPtr::new(child_tid),
                tls as c_ulong,
            )
        }
        SYS_FORK => sys_fork(current, frame),
        SYS_VFORK => sys_vfork(current, frame),
        SYS_GETPID => sys_getpid(current),
        SYS_GETPPID => sys_getppid(current),
        SYS_GETTID => sys_gettid(current),
        SYS_GETUID => sys_getuid(current),
        SYS_GETEUID => sys_geteuid(current),
        SYS_GETGID => sys_getgid(current),
        SYS_GETEGID => sys_getegid(current),
        SYS_GETRESUID => {
            sys_getresuid(
                current,
                UserPtr::new(arg0),
                UserPtr::new(arg1),
                UserPtr::new(arg2),
            )
        }
        SYS_GETRESGID => {
            sys_getresgid(
                current,
                UserPtr::new(arg0),
                UserPtr::new(arg1),
                UserPtr::new(arg2),
            )
        }
        SYS_SETUID => sys_setuid(current, arg0 as u32),
        SYS_SETGID => sys_setgid(current, arg0 as u32),
        SYS_SETRESUID => sys_setresuid(current, arg0 as u32, arg1 as u32, arg2 as u32),
        SYS_SETRESGID => sys_setresgid(current, arg0 as u32, arg1 as u32, arg2 as u32),
        SYS_SETGROUPS => sys_setgroups(current),
        SYS_SETSID => sys_setsid(current),
        SYS_GETPGID => sys_getpgid(current, arg0 as c_int),
        SYS_GETGROUPS => sys_getgroups(current, arg0 as c_int),
        SYS_GETPRIORITY => sys_getpriority(current, arg0 as c_int, arg1 as c_int),
        SYS_CAPGET => sys_capget(current, UserPtr::new(arg0), UserPtr::new(arg1)),
        SYS_UMASK => sys_umask(current, arg0 as u32),
        SYS_UNAME => sys_uname(current, UserPtr::new(arg0)),
        SYS_SYNC => sys_sync(current),
        SYS_SYSINFO => sys_sysinfo(current, UserPtr::new(arg0)),
        SYS_FUTEX => {
            sys_futex(
                current,
                UserPtr::new(arg0),
                arg1 as c_int,
                arg2 as u32,
                UserPtr::new(frame.arg3()),
                UserPtr::new(frame.arg4()),
                frame.arg5() as u32,
            )
        }
        SYS_SCHED_YIELD => sys_sched_yield(current),
        SYS_GETCPU => sys_getcpu(current, UserPtr::new(arg0), UserPtr::new(arg1)),
        SYS_SCHED_GETAFFINITY => {
            sys_sched_getaffinity(current, arg0 as c_int, arg1, UserPtr::new(arg2))
        }
        SYS_GETRUSAGE => sys_getrusage(current, arg0 as c_int, UserPtr::new(arg1)),
        SYS_GETRANDOM => sys_getrandom(current, arg0, arg1, arg2 as c_unsigned),
        SYS_CLOCK_GETTIME => sys_clock_gettime(current, arg0 as c_int, UserPtr::new(arg1)),
        SYS_GETTIMEOFDAY => sys_gettimeofday(current, UserPtr::new(arg0), UserPtr::new(arg1)),
        SYS_TIME => sys_time(current, UserPtr::new(arg0)),
        SYS_CLOCK_GETRES => sys_clock_getres(current, arg0 as c_int, UserPtr::new(arg1)),
        SYS_CLOCK_NANOSLEEP => {
            sys_clock_nanosleep(
                current,
                arg0 as c_int,
                arg1 as c_int,
                UserPtr::new(arg2),
                UserPtr::new(frame.arg3()),
            )
        }
        SYS_NANOSLEEP => sys_nanosleep(current, UserPtr::new(arg0), UserPtr::new(arg1)),
        SYS_KILL => sys_kill(current, arg0 as c_int, arg1 as c_int),
        SYS_RT_SIGACTION => {
            sys_rt_sigaction(
                current,
                arg0 as c_int,
                UserPtr::new(arg1),
                UserPtr::new(arg2),
                frame.arg3(),
            )
        }
        SYS_RT_SIGRETURN => sys_rt_sigreturn(current, frame),
        SYS_RT_SIGPROCMASK => {
            sys_rt_sigprocmask(
                current,
                arg0 as c_int,
                UserPtr::new(arg1),
                UserPtr::new(arg2),
                frame.arg3(),
            )
        }
        SYS_RT_SIGSUSPEND => sys_rt_sigsuspend(current, frame, UserPtr::new(arg0), arg1),
        SYS_PAUSE => sys_pause(current),
        SYS_SIGALTSTACK => sys_sigaltstack(current, frame, UserPtr::new(arg0), UserPtr::new(arg1)),
        SYS_TGKILL => sys_tgkill(current, arg0 as c_int, arg1 as c_int, arg2 as c_int),
        SYS_TKILL => sys_tkill(current, arg0 as c_int, arg1 as c_int),
        SYS_SOCKET => sys_socket(current, arg0 as c_int, arg1 as c_int, arg2 as c_int),
        SYS_SOCKETPAIR => {
            sys_socketpair(
                current,
                arg0 as c_int,
                arg1 as c_int,
                arg2 as c_int,
                UserPtr::new(frame.arg3()),
            )
        }
        SYS_SHUTDOWN => sys_shutdown(current, arg0 as c_int, arg1 as c_int),
        SYS_BIND => sys_bind(current, arg0 as c_int, arg1, arg2),
        SYS_LISTEN => sys_listen(current, arg0 as c_int, arg1 as c_int),
        SYS_CONNECT => sys_connect(current, arg0 as c_int, arg1, arg2),
        SYS_GETSOCKOPT => {
            sys_getsockopt(
                current,
                arg0 as c_int,
                arg1 as c_int,
                arg2 as c_int,
                UserPtr::new(frame.arg3()),
                UserPtr::new(frame.arg4()),
            )
        }
        SYS_GETSOCKNAME => {
            sys_getsockname(
                current,
                arg0 as c_int,
                UserPtr::new(arg1),
                UserPtr::new(arg2),
            )
        }
        SYS_GETPEERNAME => {
            sys_getpeername(
                current,
                arg0 as c_int,
                UserPtr::new(arg1),
                UserPtr::new(arg2),
            )
        }
        SYS_SETSOCKOPT => {
            sys_setsockopt(
                current,
                arg0 as c_int,
                arg1 as c_int,
                arg2 as c_int,
                frame.arg3(),
                frame.arg4(),
            )
        }
        SYS_ACCEPT => {
            sys_accept(
                current,
                arg0 as c_int,
                UserPtr::new(arg1),
                UserPtr::new(arg2),
            )
        }
        SYS_ACCEPT4 => {
            sys_accept4(
                current,
                arg0 as c_int,
                UserPtr::new(arg1),
                UserPtr::new(arg2),
                frame.arg3() as c_int,
            )
        }
        SYS_EXECVE => {
            sys_execve(
                current,
                UserCStr::new(arg0),
                UserPtr::new(arg1),
                UserPtr::new(arg2),
            )
        }
        SYS_WAIT4 => {
            sys_wait4(
                current,
                arg0 as c_int,
                UserPtr::new(arg1),
                arg2 as c_int,
                UserPtr::new(frame.arg3()),
            )
        }
        SYS_FCNTL => sys_fcntl(current, arg0 as c_int, arg1 as c_int, arg2 as c_long),
        SYS_PRCTL => sys_prctl(current, arg0 as c_int, arg1),
        SYS_ARCH_PRCTL => sys_arch_prctl(current, arg0 as c_int, arg1),
        SYS_SET_TID_ADDRESS => sys_set_tid_address(current, arg0 as *mut c_int),
        SYS_SET_ROBUST_LIST => sys_set_robust_list(current, arg0 as *const c_void, arg1),
        SYS_GETRLIMIT => sys_getrlimit(current, arg0 as u32, UserPtr::new(arg1)),
        SYS_PRLIMIT64 => {
            sys_prlimit64(
                current,
                arg0 as c_int,
                arg1 as u32,
                UserPtr::new(arg2),
                UserPtr::new(frame.arg3()),
            )
        }
        SYS_EXIT => sys_exit(current, arg0 as c_int),
        SYS_EXIT_GROUP => sys_exit_group(current, arg0 as c_int),
        SYS_SETXATTR | SYS_LSETXATTR | SYS_FSETXATTR | SYS_GETXATTR | SYS_LGETXATTR
        | SYS_FGETXATTR | SYS_LISTXATTR | SYS_LLISTXATTR | SYS_FLISTXATTR | SYS_REMOVEXATTR
        | SYS_LREMOVEXATTR | SYS_FREMOVEXATTR => Err(Errno::ENOTSUP),
        _ => Err(Errno::ENOSYS),
    };

    let retval = match result {
        Ok(SyscallResult::Done(retval)) => retval,
        Ok(SyscallResult::Exit(reason)) => {
            return SyscallResult::Exit(reason);
        }
        Ok(SyscallResult::Restore(ctx)) => {
            return deliver_pending_signal(current, ctx);
        }
        Err(errno) => -(errno.as_int() as c_long),
    };

    frame.set_retval(retval);

    match current.check_interrupt() {
        None => SyscallResult::Done(retval),
        Some(Interrupt::Exit) => SyscallResult::Exit(ExitReason::Success),
        Some(Interrupt::Signal) => {
            let ctx = UserContext::from_syscall_frame(frame);
            deliver_pending_signal(current, ctx)
        }
    }
}

fn deliver_pending_signal(current: &Thread, ctx: UserContext) -> SyscallResult {
    match try_deliver_pending_signal(current, ctx) {
        Some(result) => result,
        None => SyscallResult::Restore(ctx),
    }
}

/// Overwrites the context if the signal is delivered, and returns how the
/// syscall handler should proceed.
fn try_deliver_pending_signal(current: &Thread, mut ctx: UserContext) -> Option<SyscallResult> {
    match current.handle_pending_signal(&mut ctx) {
        Ok(Some(SignalDelivery::Handled)) => Some(SyscallResult::Restore(ctx)),
        Ok(Some(SignalDelivery::Terminated)) => Some(SyscallResult::Exit(ExitReason::Errored)),
        Ok(None) => None,
        Err(err) => {
            let process = current.process();
            warn!(
                "pid {} is killed while delivering signal: {:?}",
                process.id().as_int(),
                err
            );

            if let Err(errno) = process.exit(ExitStatus::Code(1)) {
                warn!("failed to exit the process: {:?}", errno);
            }

            Some(SyscallResult::Exit(ExitReason::Errored))
        }
    }
}
