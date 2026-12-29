use core::sync::atomic::AtomicU8;
use core::sync::atomic::AtomicUsize;
use core::sync::atomic::Ordering;

use ftl_types::sysinfo::CpuInfo;
use ftl_utils::spinlock::SpinLock;

use super::NUM_CPUS_MAX;
use super::get_cpuvar;
use super::local_apic::ApicId;
use super::local_apic::Ipi;
use crate::cpuvar::CpuId;
use crate::cpuvar::CpuSet;

pub(super) const IPI_VECTOR: u8 = 0xf0;

/// The number of all CPUs, including ones that are not usable. Set to 1 for
/// BSP.
static NUM_ALL_CPUS: AtomicUsize = AtomicUsize::new(1);
/// The online CPUs.
static ONLINE_CPUS: SpinLock<CpuSet> = SpinLock::new(CpuSet::empty());
/// The local APIC IDs, indexed by CPU ID.
static APIC_IDS: [AtomicU8; NUM_CPUS_MAX] = [const { AtomicU8::new(0) }; NUM_CPUS_MAX];

/// Registers a discovered CPU. It is not online yet.
pub(super) fn add_cpu(apic_id: ApicId, is_bsp: bool) {
    if is_bsp {
        APIC_IDS[0].store(apic_id.as_u8(), Ordering::Relaxed);
        return;
    }

    let index = NUM_ALL_CPUS.load(Ordering::Relaxed);
    if index >= NUM_CPUS_MAX {
        warn!("too many CPUs, ignoring APIC ID {}", apic_id.as_u8());
        return;
    }

    APIC_IDS[index].store(apic_id.as_u8(), Ordering::Relaxed);
    NUM_ALL_CPUS.store(index + 1, Ordering::Relaxed);
}

/// Returns the local APIC ID of a CPU.
pub(super) fn get_apic_id(cpu_id: CpuId) -> ApicId {
    let id = APIC_IDS[cpu_id.as_usize()].load(Ordering::Relaxed);
    ApicId::new(id)
}

/// Resolves a CPU ID from a local APIC ID.
pub(super) fn find_cpu_id(apic_id: ApicId) -> Option<CpuId> {
    for i in 0..NUM_ALL_CPUS.load(Ordering::Relaxed) {
        let cpu_id = CpuId::new(i);
        if get_apic_id(cpu_id) == apic_id {
            return Some(cpu_id);
        }
    }

    None
}

/// Returns the online CPUs.
pub(super) fn online_cpus() -> CpuSet {
    *ONLINE_CPUS.lock()
}

/// Returns the number of all CPUs. Some CPUs may not be online.
pub(super) fn num_all_cpus() -> usize {
    NUM_ALL_CPUS.load(Ordering::Relaxed)
}

pub fn cpu_info() -> CpuInfo {
    CpuInfo {
        num_all_cpus: num_all_cpus(),
        num_online_cpus: online_cpus().len(),
    }
}

/// Marks a CPU as online.
pub fn set_cpu_online(cpu_id: CpuId) {
    ONLINE_CPUS.lock().insert(cpu_id);
}

/// Sends an IPI to a CPU.
pub fn cpu_kick(cpu_id: CpuId) {
    let cpuvar = get_cpuvar();
    if cpu_id == cpuvar.cpu_id {
        return;
    }

    let apic_id = get_apic_id(cpu_id);
    cpuvar
        .arch
        .local_apic
        .send_ipi(apic_id, Ipi::Fixed(IPI_VECTOR));
}

/// Handles an IPI interrupt.
pub(super) fn handle_interrupt() {
    super::tlb::handle_tlb_shootdown();
    get_cpuvar().arch.local_apic.acknowledge_irq();
}
