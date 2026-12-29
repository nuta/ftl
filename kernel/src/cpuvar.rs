use core::cell::Cell;

use ftl_types::time::MonoTime;
use ftl_utils::static_assert;

use crate::arch;
use crate::thread::CurrentThread;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CpuId(usize);

impl CpuId {
    pub const BSP: CpuId = CpuId(0);

    pub const fn new(id: usize) -> Self {
        Self(id)
    }

    pub const fn as_usize(self) -> usize {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CpuSet(u64);

static_assert!(arch::NUM_CPUS_MAX <= u64::BITS as usize);

#[cfg_attr(not(target_arch = "x86_64"), allow(dead_code))]
impl CpuSet {
    pub const fn empty() -> Self {
        Self(0)
    }

    pub fn is_empty(&self) -> bool {
        self.0 == 0
    }

    pub fn len(&self) -> usize {
        self.0.count_ones() as usize
    }

    pub fn contains(&self, cpu_id: CpuId) -> bool {
        self.0 & (1 << cpu_id.as_usize()) != 0
    }

    pub fn insert(&mut self, cpu_id: CpuId) {
        self.0 |= 1 << cpu_id.as_usize();
    }

    pub fn remove(&mut self, cpu_id: CpuId) {
        self.0 &= !(1 << cpu_id.as_usize());
    }

    /// Pops the first ID from the set.
    pub fn pop(&mut self) -> Option<CpuId> {
        if self.0 == 0 {
            return None;
        }

        let cpu_id = CpuId(self.0.trailing_zeros() as usize);
        self.remove(cpu_id);
        Some(cpu_id)
    }

    /// Pops the first ID from the set, except the given ID.
    pub fn pop_except(&mut self, except: CpuId) -> Option<CpuId> {
        let others = self.0 & !(1 << except.as_usize());
        if others == 0 {
            return None;
        }

        let cpu_id = CpuId(others.trailing_zeros() as usize);
        self.remove(cpu_id);
        Some(cpu_id)
    }
}

pub struct CpuVar {
    pub arch: arch::CpuVar,
    pub cpu_id: CpuId,
    // Note: Do not wrap this field. The assembly assumes it is pointer to
    //       `arch::Thread`.
    pub current_thread: CurrentThread,
    pub switched_at: Cell<MonoTime>,
    pub slice_started_at: Cell<MonoTime>,
    pub need_reschedule: Cell<bool>,
    pub timer_armed_at: Cell<Option<MonoTime>>,
}

pub fn init(cpu_id: CpuId) {
    arch::set_cpuvar(
        cpu_id,
        CpuVar {
            arch: arch::CpuVar::new(cpu_id),
            cpu_id,
            current_thread: CurrentThread::new(),
            switched_at: Cell::new(MonoTime::from_nanos(0)),
            slice_started_at: Cell::new(MonoTime::from_nanos(0)),
            need_reschedule: Cell::new(false),
            timer_armed_at: Cell::new(None),
        },
    );
}
