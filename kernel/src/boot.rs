use alloc::borrow::Cow;
use core::ops::Range;
use core::{hint, slice};

use ftl_arrayvec::ArrayVec;
use ftl_types::time::Duration;

use crate::address::PAddr;
use crate::arch;
use crate::cpuvar::CpuId;

pub struct FreeRam {
    pub addr: PAddr,
    pub size: usize,
}

#[allow(unused)]
pub struct Module {
    pub start: PAddr,
    pub end: PAddr,
}

impl Module {
    #[allow(unused)]
    pub fn as_bytes(&self) -> &[u8] {
        let start: *const u8 = arch::paddr2vaddr(self.start).as_ptr();
        let end: *const u8 = arch::paddr2vaddr(self.end).as_ptr();
        let len = (end as usize).saturating_sub(start as usize);
        unsafe { slice::from_raw_parts(start, len) }
    }
}

pub const NUM_MODULES_MAX: usize = 8;
pub const NUM_VIRTIO_MMIO_MAX: usize = 32;

/// A virtio-mmio device described by the firmware (e.g. device tree).
pub struct VirtioMmio {
    pub base: PAddr,
    pub size: usize,
    pub irq: u8,
}

pub struct BootInfo {
    pub cmdline: Cow<'static, [u8]>,
    #[allow(unused)]
    pub modules: ArrayVec<Module, NUM_MODULES_MAX>,
    pub free_rams: ArrayVec<FreeRam, 8>,
    pub reserved_regions: ArrayVec<Range<PAddr>, { NUM_MODULES_MAX + 3 }>,
    pub virtio_mmio: ArrayVec<VirtioMmio, NUM_VIRTIO_MMIO_MAX>,
}

fn override_bootinfo(bootinfo: &mut BootInfo) {
    if let Some(append) = option_env!("APPEND_CMDLINE")
        && !append.is_empty()
    {
        let cmdline = bootinfo.cmdline.to_mut();
        cmdline.push(b' ');
        cmdline.extend_from_slice(append.as_bytes());
    }
}

/// The entry point for the primary/first CPU.
pub fn boot(mut bootinfo: BootInfo) {
    crate::memory::init(&mut bootinfo);
    override_bootinfo(&mut bootinfo);
    crate::cpuvar::init(CpuId::BSP);
    crate::arch::set_cpu_online(CpuId::BSP);
    let root_blk = crate::driver::init(&bootinfo.cmdline, bootinfo.virtio_mmio.as_slice());
    crate::loader::load(&bootinfo, root_blk);

    // crate::loader copies the modules into VMOs. We can reuse the regions as
    // free memory.
    for module in bootinfo.modules.drain() {
        crate::memory::PAGE_ALLOCATOR.add_region(module.start, module.end);
    }

    arch::start_secondary_cpus();
    wait_for_secondary_cpus();

    let now = arch::monotime_read();
    let micros = now.as_nanos() / 1_000;
    info!(
        "kernel is ready ({}.{:02} ms)",
        micros / 1_000,
        micros % 1_000 / 10
    );
}

/// Waits until all CPUs are online.
///
/// Otherwise, the userspace might see partial CPUs online.
fn wait_for_secondary_cpus() {
    const TIMEOUT: Duration = Duration::from_secs(1);

    let deadline = arch::monotime_read() + TIMEOUT;
    while arch::monotime_read()
        .duration_since(deadline)
        .is_none()
    {
        let cpu_info = arch::cpu_info();
        if cpu_info.num_online_cpus == cpu_info.num_all_cpus {
            return;
        }

        hint::spin_loop();
    }

    warn!("some CPUs did not come online");
}

/// The entry point for secondary CPUs.
pub fn boot_secondary(cpu_id: CpuId) {
    crate::cpuvar::init(cpu_id);
    crate::arch::set_cpu_online(cpu_id);
    trace!("CPU {} is online", cpu_id.as_usize());
}
