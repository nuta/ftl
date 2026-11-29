#[cfg(target_arch = "x86_64")]
use crate::pci::PciDevice;

#[derive(Debug)]
pub struct MmioRegion {
    paddr: usize,
    vaddr: usize,
    len: usize,
}

impl MmioRegion {
    /// # Safety
    ///
    /// `vaddr` must map [`paddr`, `paddr + len`), and be mapped forever.
    pub unsafe fn new(paddr: usize, vaddr: usize, len: usize) -> Self {
        Self { paddr, vaddr, len }
    }

    pub fn paddr(&self) -> usize {
        self.paddr
    }

    pub fn vaddr(&self) -> usize {
        self.vaddr
    }

    pub fn len(&self) -> usize {
        self.len
    }
}

#[derive(Debug)]
pub enum Bus {
    #[cfg(target_arch = "x86_64")]
    Pci(PciDevice),
    Mmio(MmioRegion),
}

#[derive(Debug)]
pub struct Device {
    pub bus: Bus,
    pub irq: u8,
}
