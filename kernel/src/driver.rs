use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::fmt;
use core::str;

use ftl_driver::device::Bus;
use ftl_driver::device::Device;
use ftl_driver::device::MmioRegion;
use ftl_driver::dma::DmaBuf;
use ftl_driver::net;
use ftl_netmux::Ipv4Addr;
use ftl_netmux::NetMask;
use ftl_netmux::PollNotifier;
use ftl_types::time::MonoTime;
use ftl_utils::alignment::align_up;
use ftl_utils::cmdline::Parser;
use ftl_utils::reserve_slot::ReserveSlot;
use ftl_utils::spinlock::SpinLock;

use crate::address::PAddr;
use crate::arch;
use crate::arch::MIN_PAGE_SIZE;
use crate::arch::paddr2vaddr;
use crate::blk::Blk;
use crate::boot::VirtioMmio;
use crate::memory::PAGE_ALLOCATOR;
use crate::memory::PageType;
use crate::nic::GLOBAL_NIC;

static DMA_FREE_LIST: SpinLock<VecDeque<DmaBuf>> = SpinLock::new(VecDeque::new());
const DMA_FREE_LIST_MAX: usize = 16;
pub const RX_BUFFER_SIZE: usize = 2048;

type NetDriver = Box<dyn net::Driver<Notifier = PollNotifier>>;

/// The list of network device drivers.
static NET_DEVICE_PROBERS: &[fn(&Device) -> Option<NetDriver>] = &[
    #[cfg(feature = "virtio_net")]
    probe_net_driver::<virtio_net::VirtioNet<PollNotifier>>,
];

pub static DRIVER_ENV: DriverEnv = DriverEnv::new();

// An environment for device drivers.
pub struct DriverEnv {
    _private: (),
}

impl DriverEnv {
    pub const fn new() -> Self {
        Self { _private: () }
    }
}

impl ftl_driver::env::Env for DriverEnv {
    fn alloc_dma(&self, len: usize) -> Result<DmaBuf, ftl_driver::env::OutOfMemoryError> {
        let len = len.max(1);

        // Try reusing a buffer from the free list.
        {
            let mut free_list = DMA_FREE_LIST.lock();
            if let Some(buf) = free_list.back()
                && buf.capacity() >= len
            {
                let mut buf = free_list.pop_back().unwrap();

                // SAFETY: We've checked the capacity is sufficient.
                unsafe {
                    buf.set_len(len);
                }
                return Ok(buf);
            }
        }

        // Allocate a new buffer.
        let capacity = align_up(len, MIN_PAGE_SIZE);
        let paddr = PAGE_ALLOCATOR
            .alloc(capacity, PageType::Zeroed)
            .ok_or(ftl_driver::env::OutOfMemoryError)?;
        let vaddr = paddr2vaddr(paddr).as_usize();

        // SAFETY: paddr/vaddr are valid, and capacity >= len.
        let buf = unsafe { DmaBuf::new(vaddr, paddr.as_usize(), capacity, len) };
        Ok(buf)
    }

    fn free_dma(&self, buf: DmaBuf) {
        let mut free_list = DMA_FREE_LIST.lock();
        if free_list.len() >= DMA_FREE_LIST_MAX
            && let Some(buf) = free_list.pop_front()
        {
            let paddr = PAddr::new(buf.paddr());
            // SAFETY: This page is allocated by global PAGE_ALLOCATOR, and
            //         capacity is unchanged.
            unsafe {
                PAGE_ALLOCATOR.free(paddr, buf.capacity());
            }
        }

        // Try to reserve a space in the free list. If it fails, free it
        // immediately.
        match free_list.reserve_slot() {
            Ok(slot) => slot.push_back(buf),
            Err(_) => {
                // SAFETY: The buffer is allocated by global PAGE_ALLOCATOR, and
                //         capacity is unchanged.
                unsafe { PAGE_ALLOCATOR.free(PAddr::new(buf.paddr()), buf.capacity()) };
            }
        }
    }

    fn print(&self, args: fmt::Arguments<'_>) {
        // TODO: better logging
        println!("{}", args)
    }
}

pub fn poll(irq: Option<u8>, now: MonoTime) {
    let pnic = GLOBAL_NIC.lock().clone();
    if let Some(pnic) = pnic {
        pnic.poll(irq, now);
        if let Some(deadline) = pnic.next_deadline() {
            crate::timer::arm(deadline);
        }
    }

    if let Some(irq) = irq {
        crate::blk::handle_irq(irq);
    }
}

#[cfg(target_arch = "x86_64")]
fn discover_pci(devices: &mut Vec<Device>) {
    use ftl_driver::pci::get_interrupt_line;

    ftl_driver::pci::enumerate(&DRIVER_ENV, |pci| {
        let irq = get_interrupt_line(&DRIVER_ENV, &pci);
        devices.push(Device {
            bus: Bus::Pci(pci),
            irq,
        });
    });
}

/// Parses `512@0xfeb00e00:12` into (base, size, irq).
fn parse_mmio_cmdline(value: &[u8]) -> (PAddr, usize, u8) {
    // TODO: Avoid parsing as a UTF-8 string once slice::split_once gets stabilized.
    let value = str::from_utf8(value).unwrap();

    // Split the string into 3 parts.
    let (size_str, rest) = value.split_once('@').unwrap();
    let (base_str, irq_str) = rest.split_once(':').unwrap();

    // Parse the size. It can be suffixed with K/M.
    let size = if let Some(kib) = size_str.strip_suffix('K') {
        kib.parse::<usize>().unwrap() * 1024
    } else if let Some(mib) = size_str.strip_suffix('M') {
        mib.parse::<usize>().unwrap() * 1024 * 1024
    } else {
        size_str.parse::<usize>().unwrap()
    };

    let base = usize::from_str_radix(base_str.strip_prefix("0x").unwrap(), 16).unwrap();
    let base = PAddr::new(base);
    let irq = irq_str.parse::<u8>().unwrap();

    (base, size, irq)
}

struct CmdlineIp {
    address: Ipv4Addr,
    gateway: Ipv4Addr,
    netmask: NetMask,
}

impl CmdlineIp {
    /// Parses `ip=<client-ip>:<server-ip>:<gw-ip>:<netmask>:<hostname>:<device>:<autoconf>`.
    fn parse(value: &[u8]) -> Option<Self> {
        let value = str::from_utf8(value).expect("invalid ip= in cmdline");
        let mut fields = value.split(':');
        let client_ip = fields.next().unwrap_or("");
        let _server = fields.next();
        let gateway_ip = fields.next().unwrap_or("");
        let netmask = fields.next().unwrap_or("");
        let _hostname = fields.next();
        let _device = fields.next();
        let autoconf = fields.next().unwrap_or("");

        if !matches!(autoconf, "off" | "none") {
            return None;
        }

        let Ok(address) = client_ip.parse::<Ipv4Addr>() else {
            return None;
        };

        let gateway = if gateway_ip.is_empty() {
            Ipv4Addr::new(0)
        } else {
            gateway_ip.parse().expect("invalid gateway in ip=")
        };

        let netmask: Ipv4Addr = netmask.parse().expect("invalid netmask in ip=");
        let netmask = NetMask::new(netmask.as_u32());
        Some(CmdlineIp {
            address,
            gateway,
            netmask,
        })
    }
}

fn get_ip_from_cmdline(cmdline: &[u8]) -> Option<CmdlineIp> {
    let parser = Parser::new(cmdline);
    for param in parser {
        let param = param.expect("failed to parse cmdline");
        if param.key == b"ip" {
            return CmdlineIp::parse(param.value);
        }
    }

    None
}

fn discover_cmdline(devices: &mut Vec<Device>, cmdline: &[u8]) {
    let parser = Parser::new(cmdline);
    for param in parser {
        let param = param.expect("failed to parse cmdline");
        match param.key {
            // Example: virtio_mmio.device=512@0xfeb00e00:12
            b"virtio_mmio.device" => {
                let (base, size, irq) = parse_mmio_cmdline(param.value);
                let vaddr = paddr2vaddr(base).as_usize();

                // SAFETY: The direct map covers device memory.
                let region = unsafe { MmioRegion::new(base.as_usize(), vaddr, size) };

                devices.push(Device {
                    bus: Bus::Mmio(region),
                    irq,
                });
            }
            _ => {
                // Unknown keys. Ignore.
            }
        }
    }
}

fn discover_virtio_mmio(devices: &mut Vec<Device>, virtio_mmio: &[VirtioMmio]) {
    for device in virtio_mmio {
        let vaddr = paddr2vaddr(device.base).as_usize();

        // SAFETY: The direct map covers device memory.
        let region = unsafe { MmioRegion::new(device.base.as_usize(), vaddr, device.size) };

        if devices.try_reserve(1).is_err() {
            warn!("failed to allocate a virtio-mmio device entry");
            return;
        }

        devices.push(Device {
            bus: Bus::Mmio(region),
            irq: device.irq,
        });
    }
}

fn discover_devices(cmdline: &[u8], virtio_mmio: &[VirtioMmio]) -> Vec<Device> {
    let mut devices = Vec::new();
    #[cfg(target_arch = "x86_64")]
    discover_pci(&mut devices);
    discover_virtio_mmio(&mut devices, virtio_mmio);
    discover_cmdline(&mut devices, cmdline);
    devices
}

fn probe_net_driver<D>(device: &Device) -> Option<NetDriver>
where
    D: net::Driver<Notifier = PollNotifier> + 'static,
{
    let driver = D::probe(&DRIVER_ENV, device)?;
    Some(Box::new(driver))
}

fn init_net_driver(cmdline: &[u8], driver: NetDriver, irq: u8) {
    let pnic = Arc::new(ftl_netmux::Nic::new_physical(
        &DRIVER_ENV,
        RX_BUFFER_SIZE,
        driver,
        irq,
    ));

    {
        let mut lock = GLOBAL_NIC.lock();
        if lock.is_some() {
            warn!("multiple network devices are not supported, ignoring");
            return;
        }

        *lock = Some(pnic.clone());
    }

    // Enable the network driver IRQ. This must done before starting DHCP.
    // Otherwise, DHCP replies may arrive too early, before unmasking IRQ.
    arch::interrupt_acquire(irq).expect("failed to enable net IRQ");

    match get_ip_from_cmdline(cmdline) {
        Some(ip) => {
            info!(
                "IP configured from cmdline: address {}, gateway {}, netmask {}",
                ip.address, ip.gateway, ip.netmask
            );
            pnic.set_static_ip(ip.address, ip.gateway, ip.netmask);
        }
        None => {
            pnic.start_dhcp(arch::monotime_read());
            if let Some(deadline) = pnic.next_deadline() {
                crate::timer::arm(deadline);
            }
        }
    }
}

pub fn init(cmdline: &[u8], virtio_mmio: &[VirtioMmio]) -> Option<Blk> {
    let devices = discover_devices(cmdline, virtio_mmio);
    trace!("discovered {} devices", devices.len());

    let mut root_blk = None;

    for device in &devices {
        for probe in NET_DEVICE_PROBERS {
            if let Some(driver) = probe(device) {
                init_net_driver(cmdline, driver, device.irq);
                break;
            }
        }

        if let Some(blk) = crate::blk::probe(device) {
            if root_blk.is_some() {
                warn!("multiple block devices are not supported, ignoring");
            } else {
                root_blk = Some(blk);
            }
        }
    }

    root_blk
}
