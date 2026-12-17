#[derive(Clone, Copy)]
pub struct SyscallFrame {
    pub nr: usize,
}

impl SyscallFrame {
    pub fn nr(&self) -> usize {
        self.nr
    }

    pub fn arg0(&self) -> usize {
        todo!()
    }

    pub fn arg1(&self) -> usize {
        todo!()
    }

    pub fn arg2(&self) -> usize {
        todo!()
    }

    pub fn arg3(&self) -> usize {
        todo!()
    }

    pub fn arg4(&self) -> usize {
        todo!()
    }

    pub fn arg5(&self) -> usize {
        todo!()
    }

    pub fn set_retval(&mut self, _retval: isize) {
        todo!()
    }

    pub fn sp(&self) -> usize {
        todo!()
    }

    pub fn set_sp(&mut self, _sp: usize) {
        todo!()
    }
}

pub struct FaultFrame {
    pub rip: usize,
    pub rsp: usize,
    pub fault: ftl_types::thread::Fault,
    pub addr: usize,
    pub info: usize,
}

impl FaultFrame {
    pub fn pc(&self) -> usize {
        self.rip
    }

    pub fn sp(&self) -> usize {
        self.rsp
    }
}

pub const FAULT_REGS_SIZE: usize = 0;

pub unsafe fn usercopy(dst: *mut u8, src: *const u8, len: usize) -> usize {
    unsafe { core::ptr::copy_nonoverlapping(src, dst, len) };
    len
}

pub fn trigger_read_fault(_addr: usize) -> Result<(), crate::types::errno::Errno> {
    Ok(())
}

pub fn trigger_write_fault(_addr: usize) -> Result<(), crate::types::errno::Errno> {
    Ok(())
}

pub unsafe fn usercopy_cstr(
    dst: *mut u8,
    src: *const u8,
    len: usize,
) -> Result<usize, crate::types::errno::Errno> {
    for i in 0..len {
        let byte = unsafe { src.add(i).read() };
        unsafe { dst.add(i).write(byte) };
        if byte == 0 {
            return Ok(i);
        }
    }

    Ok(len)
}

pub fn recover_from_unresolved_fault(_frame: &mut FaultFrame) -> bool {
    false
}

pub fn recover_from_usercopy_fault(_frame: &mut FaultFrame) -> bool {
    false
}

pub extern "C" fn syscall_handler() -> ! {
    let mut frame = SyscallFrame { nr: 0 };
    crate::syscall::handle_syscall(&mut frame as *mut SyscallFrame);
    todo!()
}

pub extern "C" fn fault_handler() -> ! {
    let mut frame = FaultFrame {
        rip: 0,
        rsp: 0,
        fault: ftl_types::thread::Fault::PageFault,
        addr: 0,
        info: 0,
    };
    crate::fault::handle_fault(&mut frame as *mut FaultFrame);
    todo!()
}

pub extern "C" fn restore_regs() -> ! {
    todo!()
}

#[derive(Clone, Copy)]
pub struct UserContext;

impl UserContext {
    pub fn from_syscall_frame(_frame: &SyscallFrame) -> Self {
        todo!()
    }

    pub fn from_fault_frame(_frame: &FaultFrame) -> Self {
        todo!()
    }

    pub fn sp(&self) -> usize {
        todo!()
    }

    pub fn enter_signal(
        &mut self,
        _sp: usize,
        _handler: usize,
        _restorer: Option<usize>,
        _info: crate::types::signal::SigInfo,
        _stack: crate::types::signal::StackT,
        _sigmask: crate::signal::SignalSet,
    ) -> Result<(), crate::types::errno::Errno> {
        todo!()
    }

    pub fn return_from_signal(
        _sp: usize,
    ) -> Result<(Self, crate::signal::SignalSet), crate::types::errno::Errno> {
        todo!()
    }

    pub fn restore(&self) -> ! {
        todo!()
    }
}
