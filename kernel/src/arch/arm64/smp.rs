use core::arch::asm;

use ftl_arrayvec::ArrayVec;
use ftl_dtb_parser::Dtb;
use ftl_utils::spinlock::SpinLock;

use super::NUM_CPUS_MAX;
use super::boot::arm64_secondary_boot;
use super::get_cpuvar;
use super::gic::GIC;
use super::vmspace::vaddr2paddr;
use crate::address::PAddr;
use crate::address::VAddr;
use crate::cpuvar::CpuId;

const PSCI_CPU_ON: usize = 0xc400_0003;
const PSCI_ALREADY_ON: i32 = -4;

/// The hardware ID of a CPU (MPIDR_EL1).
#[derive(Debug, Clone, Copy)]
pub(super) struct Mpidr(u64);

impl Mpidr {
    pub const fn new(mpidr: u64) -> Self {
        Self(mpidr)
    }

    pub const fn as_u64(self) -> u64 {
        self.0
    }
}

/// The CPUs found in the device tree, including BSP.
static CPUS: SpinLock<Option<ArrayVec<Mpidr, NUM_CPUS_MAX>>> = SpinLock::new(None);

/// Turns on a CPU using Power State Coordination Interface (PSCI).
fn psci_cpu_on(mpidr: Mpidr, entry: PAddr, cpu_id: CpuId) -> Result<(), i32> {
    let retval: usize;
    unsafe {
        asm!(
            // Start the CPU.
            // FIXME: Some machines use SMC. Read the device tree instead.
            "hvc #0",
            inout("x0") PSCI_CPU_ON => retval,
            in("x1") mpidr.as_u64(),    // The target CPU.
            in("x2") entry.as_usize(),  // The entry point.
            in("x3") cpu_id.as_usize(), // The context.
            clobber_abi("C"), // PSCI's calling convention
            options(nostack),
        );
    }

    match retval as i32 {
        0 => Ok(()),
        err => Err(err),
    }
}

pub fn start_secondary_cpus() {
    let Some(cpus) = CPUS.lock().take() else {
        return;
    };

    let entry = vaddr2paddr(VAddr::new(arm64_secondary_boot as *const () as usize));
    let mut next_id = 1;
    for mpidr in &cpus {
        if next_id >= NUM_CPUS_MAX {
            break;
        }

        match psci_cpu_on(*mpidr, entry, CpuId::new(next_id)) {
            Ok(()) => {
                next_id += 1;
            }
            Err(PSCI_ALREADY_ON) => {
                // This is BSP.
            }
            Err(err) => {
                warn!(
                    "failed to start CPU #{}: PSCI error {}",
                    mpidr.as_u64(),
                    err
                );
            }
        }
    }
}

pub fn set_cpu_online(_cpu_id: CpuId) {}

/// Sends an IPI to a CPU.
pub fn cpu_kick(cpu_id: CpuId) {
    if cpu_id == get_cpuvar().cpu_id {
        // Don't send an IPI to the current CPU.
        return;
    }

    if let Some(gic) = GIC.lock().as_ref() {
        gic.send_ipi(cpu_id);
    }
}

pub(super) fn init(dtb: Dtb<'static>) {
    *CPUS.lock() = Some(super::dtb::find_cpus(dtb));
}
