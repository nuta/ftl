use core::arch::asm;
use core::mem::MaybeUninit;

use super::NUM_CPUS_MAX;
use crate::cpuvar::CpuId;

const MAGIC: u64 = 0xc12c_12c1_2c12_c12c;

static mut CPU_VARS: [MaybeUninit<crate::cpuvar::CpuVar>; NUM_CPUS_MAX] =
    [const { MaybeUninit::uninit() }; NUM_CPUS_MAX];

#[repr(C)]
pub struct CpuVar {
    magic: u64,
    pub(super) kernel_sp: u64,
}

impl CpuVar {
    pub fn new(cpu_id: CpuId) -> Self {
        Self {
            magic: MAGIC,
            kernel_sp: super::boot::kernel_stack_top(cpu_id),
        }
    }
}

pub fn get_cpuvar() -> &'static crate::cpuvar::CpuVar {
    let cpuvar = unsafe {
        let tpidr: u64;
        asm!("mrs {}, tpidr_el1", out(reg) tpidr);
        debug_assert!(tpidr != 0);
        &*(tpidr as *mut crate::cpuvar::CpuVar)
    };

    debug_assert_eq!(cpuvar.arch.magic, MAGIC);
    cpuvar
}

pub fn set_cpuvar(cpu_id: CpuId, value: crate::cpuvar::CpuVar) {
    let index = cpu_id.as_usize();
    assert!(index < NUM_CPUS_MAX);

    unsafe {
        let cpu_var = &mut CPU_VARS[index];
        cpu_var.write(value);
        asm!("msr tpidr_el1, {}", in(reg) cpu_var.as_mut_ptr());
    }
}
