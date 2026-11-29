use ftl_driver::device::Bus;
use ftl_driver::device::Device;
use ftl_driver::env::Env;
use ftl_driver::warn;

use crate::transport::DeviceType;
use crate::transport::Error;
use crate::transport::IsrStatus;
use crate::transport::VirtioTransport;
use crate::virtio_mmio::VirtioMmio;
#[cfg(target_arch = "x86_64")]
use crate::virtio_pci::VirtioPci;
use crate::virtqueue::VirtQueue;

const MMIO_MIN_SIZE: usize = 0x200;

#[cfg(target_arch = "x86_64")]
const PCI_VENDOR_VIRTIO: u16 = 0x1af4;

pub enum Transport {
    #[cfg(target_arch = "x86_64")]
    Pci(VirtioPci),
    Mmio(VirtioMmio),
}

impl Transport {
    pub fn probe(env: &dyn Env, device: &Device, device_type: DeviceType) -> Option<Self> {
        match &device.bus {
            #[cfg(target_arch = "x86_64")]
            Bus::Pci(pci) => probe_pci(env, pci, device_type),
            Bus::Mmio(region) => probe_mmio(env, region, device_type),
        }
    }
}

macro_rules! dispatch {
    ($self:expr, $t:ident => $body:expr) => {
        match $self {
            #[cfg(target_arch = "x86_64")]
            Transport::Pci($t) => $body,
            Transport::Mmio($t) => $body,
        }
    };
}

impl VirtioTransport for Transport {
    fn acknowledge(&self, env: &dyn Env) {
        dispatch!(self, t => t.acknowledge(env))
    }

    fn read_device_features(&self, env: &dyn Env) -> u32 {
        dispatch!(self, t => t.read_device_features(env))
    }

    fn write_guest_features(&self, env: &dyn Env, guest_features: u32) -> Result<(), Error> {
        dispatch!(self, t => t.write_guest_features(env, guest_features))
    }

    fn is_modern(&self) -> bool {
        dispatch!(self, t => t.is_modern())
    }

    fn driver_ok(&self, env: &dyn Env) {
        dispatch!(self, t => t.driver_ok(env))
    }

    fn setup_virtqueue<C>(&self, env: &dyn Env, queue_index: u16) -> Result<VirtQueue<C>, Error> {
        dispatch!(self, t => t.setup_virtqueue(env, queue_index))
    }

    fn read_device_config8(&self, env: &dyn Env, offset: u16) -> u8 {
        dispatch!(self, t => t.read_device_config8(env, offset))
    }

    fn read_isr(&self, env: &dyn Env) -> IsrStatus {
        dispatch!(self, t => t.read_isr(env))
    }

    fn notify<C>(&self, env: &dyn Env, virtqueue: &VirtQueue<C>) {
        dispatch!(self, t => t.notify(env, virtqueue))
    }
}

#[cfg(target_arch = "x86_64")]
fn probe_pci(
    env: &dyn Env,
    pci: &ftl_driver::pci::PciDevice,
    device_type: DeviceType,
) -> Option<Transport> {
    use ftl_driver::pci::get_bar;
    use ftl_driver::pci::set_bus_master;

    if pci.vendor != PCI_VENDOR_VIRTIO {
        return None;
    }

    if !(0x1000..=0x103f).contains(&pci.device) {
        return None;
    }

    if pci.subsystem_id != device_type as u16 {
        return None;
    }

    let bar0 = get_bar(env, pci, 0);
    if bar0 & 1 == 0 {
        warn!(env, "virtio-pci BAR0 is not I/O space");
        return None;
    }

    set_bus_master(env, pci, true);
    let iobase = (bar0 & 0xffff_fffc) as u16;
    Some(Transport::Pci(VirtioPci::new(iobase)))
}

fn probe_mmio(
    env: &dyn Env,
    region: &ftl_driver::device::MmioRegion,
    device_type: DeviceType,
) -> Option<Transport> {
    if region.len() < MMIO_MIN_SIZE {
        warn!(
            env,
            "virtio-mmio region too small: {:#x} bytes at {:#x}",
            region.len(),
            region.paddr()
        );
        return None;
    }

    // SAFETY: The mapping covers MMIO_MIN_SIZE bytes.
    let Ok(transport) = (unsafe { VirtioMmio::new(region.vaddr()) }) else {
        return None;
    };

    if transport.device_id() != device_type as u32 {
        return None;
    }

    Some(Transport::Mmio(transport))
}
