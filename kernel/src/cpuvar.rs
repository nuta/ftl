use core::cell::Cell;

use ftl_types::time::MonoTime;

use crate::arch;
use crate::thread::CurrentThread;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CpuId(usize);

impl CpuId {
    pub const BSP: CpuId = CpuId(0);

    pub const fn as_usize(self) -> usize {
        self.0
    }
}

pub struct CpuVar {
    pub arch: arch::CpuVar,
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
            current_thread: CurrentThread::new(),
            switched_at: Cell::new(MonoTime::from_nanos(0)),
            slice_started_at: Cell::new(MonoTime::from_nanos(0)),
            need_reschedule: Cell::new(false),
            timer_armed_at: Cell::new(None),
        },
    );
}
