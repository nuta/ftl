use alloc::borrow::Cow;

use ftl_arrayvec::ArrayVec;
use ftl_dtb_parser::Dtb;
use ftl_dtb_parser::Node;
use ftl_utils::formatter::ByteSize;

use super::NUM_CPUS_MAX;
use super::gic::IntId;
use super::smp::Mpidr;
use super::vmspace::paddr2vaddr;
use crate::address::PAddr;
use crate::boot::BootInfo;
use crate::boot::FreeRam;
use crate::boot::Module;
use crate::boot::NUM_VIRTIO_MMIO_MAX;
use crate::boot::VirtioMmio;

fn is_compatible(compatible: &[u8], name: &[u8]) -> bool {
    for entry in compatible.split(|b| *b == 0) {
        if entry == name {
            return true;
        }
    }

    false
}

/// Parses the `index`-th interrupt in a GIC `interrupts` property.
fn parse_gic_interrupt(node: &Node<'_>, index: usize) -> Option<IntId> {
    let prop = node.find_prop(b"interrupts")?;
    let Ok(cells) = prop.as_u32_array() else {
        return None;
    };

    // Each interrupt is 3 cells: <kind number flags>.
    let start = index * 3;
    let Some([kind, number, _flags]) = cells.get(start..start + 3) else {
        return None;
    };

    let number = number.get();
    match kind.get() {
        0 => Some(IntId::new(32 + number)), // SPI
        1 => Some(IntId::new(16 + number)), // PPI
        _ => None,
    }
}

/// Parses the device tree.
pub(super) fn parse(dtb_paddr: PAddr) -> Dtb<'static> {
    let dtb_ptr: *const u8 = paddr2vaddr(dtb_paddr).as_ptr();

    // SAFETY: The dtb region is marked as reserved in bootinfo_from_dtb.
    unsafe { Dtb::parse_from_ptr(dtb_ptr) }.expect("invalid device tree")
}

/// Finds the first node whose `compatible` property contains `name`.
fn find_compatible(dtb: Dtb<'static>, name: &[u8]) -> Option<Node<'static>> {
    for node in dtb.nodes() {
        let Ok(node) = node else {
            return None;
        };

        let Some(compatible) = node.find_prop(b"compatible") else {
            continue;
        };

        if is_compatible(compatible.as_bytes(), name) {
            return Some(node);
        }
    }

    None
}

/// Reads the `reg` property of a node, as a physical address.
fn reg_base_addr(node: &Node<'static>) -> Option<PAddr> {
    let Ok(Some(reg)) = node.reg(0) else {
        return None;
    };

    Some(PAddr::new(reg.addr as usize))
}

pub(super) fn find_console(dtb: Dtb<'static>) -> Option<(PAddr, IntId)> {
    let node = find_compatible(dtb, b"arm,pl011")?;
    let base = reg_base_addr(&node)?;
    let intid = parse_gic_interrupt(&node, 0)?;
    Some((base, intid))
}

/// Finds the virtual timer interrupt of the ARM Generic Timer.
pub(super) fn find_timer(dtb: Dtb<'static>) -> Option<IntId> {
    let node = find_compatible(dtb, b"arm,armv8-timer")?;

    // The 3rd (0-based) slot is for virtual timer interrupt.
    parse_gic_interrupt(&node, 2)
}

/// Finds the GICv2. Returns the base addresses of the distributor and the CPU
/// interface.
pub(super) fn find_gicv2(dtb: Dtb<'static>) -> Option<(PAddr, PAddr)> {
    let node = find_compatible(dtb, b"arm,cortex-a15-gic")?;
    let Ok(Some(gicd)) = node.reg(0) else {
        return None;
    };
    let Ok(Some(gicc)) = node.reg(1) else {
        return None;
    };

    let gicd_base = PAddr::new(gicd.addr as usize);
    let gicc_base = PAddr::new(gicc.addr as usize);
    Some((gicd_base, gicc_base))
}

/// Finds the GICv3. Returns the base addresses of the distributor and the
/// redistributors.
pub(super) fn find_gicv3(dtb: Dtb<'static>) -> Option<(PAddr, PAddr)> {
    let node = find_compatible(dtb, b"arm,gic-v3")?;
    let Ok(Some(gicd)) = node.reg(0) else {
        return None;
    };
    let Ok(Some(gicr)) = node.reg(1) else {
        return None;
    };

    let gicd_base = PAddr::new(gicd.addr as usize);
    let gicr_base = PAddr::new(gicr.addr as usize);
    Some((gicd_base, gicr_base))
}

/// Finds all CPUs.
pub(super) fn find_cpus(dtb: Dtb<'static>) -> ArrayVec<Mpidr, NUM_CPUS_MAX> {
    let mut cpus = ArrayVec::new();
    for node in dtb.nodes() {
        let node = node.expect("failed to parse device tree");
        let Some(device_type) = node.find_prop(b"device_type") else {
            continue;
        };

        if device_type.as_cstr() != Ok(b"cpu") {
            continue;
        }

        let Ok(Some(reg)) = node.reg(0) else {
            warn!("cpu: invalid reg");
            continue;
        };

        if cpus.try_push(Mpidr::new(reg.addr)).is_err() {
            warn!("cpu: too many CPUs");
            break;
        }
    }

    cpus
}

/// Finds all virtio-mmio devices.
fn find_virtio_mmio(dtb: Dtb<'static>) -> ArrayVec<VirtioMmio, NUM_VIRTIO_MMIO_MAX> {
    let mut devices = ArrayVec::new();
    for node in dtb.nodes() {
        let node = node.expect("failed to parse device tree");
        let Some(compatible) = node.find_prop(b"compatible") else {
            continue;
        };

        if !is_compatible(compatible.as_bytes(), b"virtio,mmio") {
            continue;
        }

        let Ok(Some(reg)) = node.reg(0) else {
            warn!("virtio-mmio: invalid reg");
            continue;
        };

        let Some(intid) = parse_gic_interrupt(&node, 0) else {
            warn!("virtio-mmio: invalid interrupts");
            continue;
        };

        let Ok(irq) = u8::try_from(intid.as_u32()) else {
            warn!("virtio-mmio: too large interrupt ID: {:?}", intid);
            continue;
        };

        let device = VirtioMmio {
            base: PAddr::new(reg.addr as usize),
            size: reg.size as usize,
            irq,
        };

        if devices.try_push(device).is_err() {
            warn!("virtio-mmio: too many devices");
            break;
        }
    }

    devices
}

pub(super) fn find_rtc(dtb: Dtb<'static>) -> Option<PAddr> {
    let node = find_compatible(dtb, b"arm,pl031")?;
    reg_base_addr(&node)
}

pub(super) fn find_rng_seed(dtb: Dtb<'static>) -> Option<&'static [u8]> {
    for node in dtb.nodes() {
        let Ok(node) = node else {
            return None;
        };

        if node.name() == b"chosen" {
            let seed = node.find_prop(b"rng-seed")?;
            return Some(seed.as_bytes());
        }
    }

    None
}

pub(super) fn bootinfo_from_dtb(dtb: Dtb<'static>, dtb_paddr: PAddr) -> BootInfo {
    let mut cmdline: &'static [u8] = b"";
    let mut initrd_start = None;
    let mut initrd_end = None;
    let mut free_rams = ArrayVec::<FreeRam, 8>::new();
    for node in dtb.nodes() {
        let node = node.expect("failed to parse device tree");
        let name = node.name();
        if name == b"chosen" {
            for prop in node.props() {
                match prop.name() {
                    b"bootargs" => {
                        cmdline = prop.as_cstr().expect("invalid bootargs");
                    }
                    b"linux,initrd-start" => {
                        let start = prop.as_u64().expect("invalid linux,initrd-start");
                        initrd_start = Some(start);
                    }
                    b"linux,initrd-end" => {
                        let end = prop.as_u64().expect("invalid linux,initrd-end");
                        initrd_end = Some(end);
                    }
                    _ => {}
                }
            }
        } else if name.starts_with(b"memory@") {
            let Some(reg) = node.reg(0).expect("invalid memory reg") else {
                continue;
            };

            let addr = PAddr::new(reg.addr as usize);
            let size = reg.size as usize;
            if free_rams.try_push(FreeRam { addr, size }).is_err() {
                trace!("too many free RAM regions: {addr} {}", ByteSize(size));
            }
        }
    }

    // The initrd (system.elf) passed by QEMU's -initrd option.
    let mut modules = ArrayVec::new();
    if let (Some(start), Some(end)) = (initrd_start, initrd_end) {
        let start = PAddr::new(start as usize);
        let end = PAddr::new(end as usize);
        if modules.try_push(Module { start, end }).is_err() {
            trace!("too many modules: {start} - {end}");
        }
    }

    let mut reserved_regions = ArrayVec::new();

    // Reserve the kernel memory region.
    reserved_regions
        .try_push(super::vmspace::get_kernel_reserved_range())
        .expect("too many reserved regions");

    // Reserve the modules (e.g. system.elf).
    for module in &modules {
        reserved_regions
            .try_push(module.start..module.end)
            .expect("too many reserved regions");
    }

    // Reserve the device tree. We can't free it because the cmdline string
    // points into it.
    let dtb_end = PAddr::new(dtb_paddr.as_usize() + dtb.len());
    reserved_regions
        .try_push(dtb_paddr..dtb_end)
        .expect("too many reserved regions");

    BootInfo {
        cmdline: Cow::Borrowed(cmdline),
        free_rams,
        modules,
        reserved_regions,
        virtio_mmio: find_virtio_mmio(dtb),
    }
}
