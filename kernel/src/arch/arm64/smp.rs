use crate::cpuvar::CpuId;

// TODO: Support SMP.

pub fn start_secondary_cpus() {}

pub fn set_cpu_online(_cpu_id: CpuId) {}

pub fn cpu_kick(_cpu_id: CpuId) {}
