#[repr(usize)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SysInfo {
    Cpu = 0,
}

impl SysInfo {
    pub const fn from_usize(value: usize) -> Option<Self> {
        match value {
            0 => Some(Self::Cpu),
            _ => None,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct CpuInfo {
    /// The number of all CPUs, including ones might not be usable/started yet.
    pub num_all_cpus: usize,
    /// The number of online CPUs that are usable.
    pub num_online_cpus: usize,
}
