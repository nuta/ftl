use alloc::borrow::Cow;

use ftl_arrayvec::ArrayVec;
use ftl_types::error::ErrorCode;
use ftl_types::sysinfo::CpuInfo;
use ftl_types::thread::PageFaultInfo;
use ftl_types::thread::RegsKind;
use ftl_types::thread::SyscallRegs;
use ftl_types::vmspace::PageAttrs;

use crate::address::PAddr;
use crate::address::UAddr;
use crate::address::USlice;
use crate::address::VAddr;
use crate::boot::BootInfo;
use crate::cpuvar::CpuId;
use crate::quota::Quota;
use crate::shared_ref::SharedRef;

pub const MIN_PAGE_SIZE: usize = 4096;
pub const NUM_CPUS_MAX: usize = 1;
pub const USER_ADDR_END: usize = 0x8000_0000;
pub const DIRECT_MAP_END: PAddr = PAddr::new(usize::MAX);

pub fn cpu_kick(_cpu_id: CpuId) {}

pub fn start_secondary_cpus() {}

pub fn cpu_info() -> CpuInfo {
    CpuInfo {
        num_all_cpus: NUM_CPUS_MAX,
        num_online_cpus: NUM_CPUS_MAX,
    }
}

pub fn set_cpu_online(_cpu_id: CpuId) {}

pub fn interrupt_acquire(_irq: u8) -> Result<(), ErrorCode> {
    Ok(())
}

pub fn console_write(_bytes: &[u8]) {}

pub fn console_read(_bytes: &mut [u8]) -> usize {
    todo!()
}

pub fn random_read(_buf: &mut [u8]) {
    todo!()
}

pub fn monotime_read() -> ftl_types::time::MonoTime {
    todo!()
}

pub fn walltime_read() -> ftl_types::time::WallTime {
    todo!()
}

pub fn timer_set(_deadline: ftl_types::time::MonoTime) {
    todo!()
}

pub unsafe fn usercopy_read(src: UAddr, dst: *mut u8, len: usize) -> Result<(), ErrorCode> {
    unsafe { core::ptr::copy_nonoverlapping(src.as_usize() as *const u8, dst, len) }
    Ok(())
}

pub unsafe fn usercopy_write(src: *const u8, dst: UAddr, len: usize) -> Result<usize, ErrorCode> {
    unsafe { core::ptr::copy_nonoverlapping(src, dst.as_usize() as *mut u8, len) }
    Ok(len)
}

pub fn paddr2vaddr(_paddr: PAddr) -> VAddr {
    todo!()
}

pub struct VmSpace {}

impl VmSpace {
    pub fn new(_quota: SharedRef<Quota>) -> Result<Self, ErrorCode> {
        todo!()
    }

    pub fn switch(&self) {
        todo!()
    }

    pub fn map(
        &self,
        _uaddr: UAddr,
        _paddr: PAddr,
        _len: usize,
        _attrs: PageAttrs,
    ) -> Result<(), ErrorCode> {
        todo!()
    }

    pub fn flush_tlb(&self, _uaddr: UAddr, _len: usize) {}

    pub fn unmap(&self, _uaddr: UAddr, _len: usize) -> Result<(), ErrorCode> {
        todo!()
    }
}

pub struct Thread {}

impl Thread {
    pub fn new(_syscall_pc: usize, _fault_pc: usize, _system_sp: usize) -> Result<Self, ErrorCode> {
        todo!()
    }

    pub fn set_start_regs(&mut self, _pc: usize, _sp: usize) {
        todo!()
    }

    pub fn get_syscall_regs(&self) -> SyscallRegs {
        todo!()
    }

    pub fn set_syscall_retval(&mut self, _retval: usize) {
        todo!()
    }

    pub fn write_regs(&mut self, _kind: RegsKind, _regs: USlice) -> Result<(), ErrorCode> {
        todo!()
    }

    pub fn copy_regs_from_current(
        &mut self,
        _current: &Self,
        _kind: RegsKind,
    ) -> Result<(), ErrorCode> {
        todo!()
    }

    pub fn jump(&mut self, _frame: UAddr) -> Result<(), ErrorCode> {
        todo!()
    }

    pub fn save_fpu(&self) {
        todo!()
    }

    pub fn restore_fpu(&self) {
        todo!()
    }
}

pub struct CpuVar {}

impl CpuVar {
    pub fn new(_cpu_id: CpuId) -> Self {
        Self {}
    }
}

pub fn get_cpuvar() -> &'static crate::cpuvar::CpuVar {
    todo!()
}

pub fn set_cpuvar(_cpu_id: CpuId, _cpuvar: crate::cpuvar::CpuVar) {
    todo!()
}

#[unsafe(no_mangle)]
pub fn host_handle_syscall() -> ! {
    crate::syscall::handle_syscall();
    todo!()
}

#[unsafe(no_mangle)]
pub fn host_handle_timer_interrupt() {
    let now = monotime_read();
    crate::timer::handle_interrupt(now);
    crate::driver::poll(None, now);
}

#[unsafe(no_mangle)]
pub fn host_handle_interrupt(irq: u8) {
    crate::console::handle_interrupt();
    crate::driver::poll(Some(irq), monotime_read());
}

#[unsafe(no_mangle)]
pub fn host_handle_page_fault(fault_addr: UAddr, info: PageFaultInfo) -> Result<(), ErrorCode> {
    let thread = get_cpuvar().current_thread.thread();
    thread.vmspace().handle_page_fault(fault_addr, info)
}

#[unsafe(no_mangle)]
pub fn main() {
    crate::boot::boot(BootInfo {
        cmdline: Cow::Borrowed(b""),
        free_rams: ArrayVec::new(),
        modules: ArrayVec::new(),
        reserved_regions: ArrayVec::new(),
        virtio_mmio: ArrayVec::new(),
    });

    todo!()
}
