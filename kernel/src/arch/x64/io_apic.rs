use core::ptr;

use ftl_types::error::ErrorCode;
use ftl_utils::spinlock::SpinLock;

use super::get_cpuvar;
use super::paddr2vaddr;
use crate::address::PAddr;
use crate::address::VAddr;

static IOAPIC: SpinLock<Option<IoApic>> = SpinLock::new(None);

fn read_ioapic(base: VAddr, reg: u32) -> u32 {
    unsafe {
        // IOREGSEL
        ptr::write_volatile(base.as_usize() as *mut u32, reg);
        // IOWIN
        ptr::read_volatile((base.as_usize() + 0x10) as *const u32)
    }
}

fn write_ioapic(base: VAddr, reg: u32, value: u32) {
    unsafe {
        // IOREGSEL
        ptr::write_volatile(base.as_usize() as *mut u32, reg);
        // IOWIN
        ptr::write_volatile((base.as_usize() + 0x10) as *mut u32, value);
    }
}

fn redir_reg_low(irq: u8) -> u32 {
    REDIR_TABLE_BASE + (irq as u32) * 2
}

fn redir_reg_high(irq: u8) -> u32 {
    redir_reg_low(irq) + 1
}

const REG_IOAPICVER: u32 = 0x01;
const REDIR_TABLE_BASE: u32 = 0x10;
const REDIR_TRIGGER_LEVEL: u32 = 1 << 15;
pub(super) const IRQ_VECTOR_BASE: u8 = 32;

#[derive(Clone, Copy)]
pub enum TriggerMode {
    Edge,
    Level,
}

pub struct IoApic {
    base: VAddr,
    num_entries: u8,
}

impl IoApic {
    fn init(base: VAddr) -> Self {
        let ver = read_ioapic(base, REG_IOAPICVER);
        let num_entries = ((ver >> 16) & 0xff) as u8 + 1;
        Self { base, num_entries }
    }

    pub fn enable_irq(&mut self, irq: u8, trigger: TriggerMode) -> Result<(), ErrorCode> {
        self.enable_irq_at(irq, irq, trigger)
    }

    pub fn enable_irq_at(
        &mut self,
        redir_index: u8,
        irq: u8,
        trigger: TriggerMode,
    ) -> Result<(), ErrorCode> {
        if redir_index >= self.num_entries {
            return Err(ErrorCode::OutOfBounds);
        }

        let vector = IRQ_VECTOR_BASE + irq;

        let mut low = vector as u32;
        if let TriggerMode::Level = trigger {
            low |= REDIR_TRIGGER_LEVEL;
        }

        // Unmasked, active-high, "fixed" delivery.
        write_ioapic(self.base, redir_reg_low(redir_index), low);
        // Destination: BSP (APIC ID 0)
        write_ioapic(self.base, redir_reg_high(redir_index), 0);

        Ok(())
    }
}

pub fn init(base: PAddr) {
    let mut lock = IOAPIC.lock();
    if lock.is_some() {
        trace!("I/O APIC is already initialized");
        return;
    }

    trace!("I/O APIC base: {}", base);
    let base = paddr2vaddr(base);
    let ioapic = IoApic::init(base);
    *lock = Some(ioapic);
}

pub fn enable_irq(irq: u8, trigger: TriggerMode) -> Result<(), ErrorCode> {
    let mut lock = IOAPIC.lock();
    let ioapic = lock.as_mut().expect("I/O APIC is not initialized");
    ioapic.enable_irq(irq, trigger)
}

pub fn interrupt_acquire(irq: u8) -> Result<(), ErrorCode> {
    enable_irq(irq, TriggerMode::Level)
}

pub fn interrupt_acknowledge(_irq: u8) {
    get_cpuvar().arch.local_apic.acknowledge_irq();
}
