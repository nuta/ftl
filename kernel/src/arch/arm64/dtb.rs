use alloc::borrow::Cow;

use ftl_arrayvec::ArrayVec;
use ftl_dtb_parser::Dtb;
use ftl_utils::formatter::ByteSize;

use super::vmspace::paddr2vaddr;
use crate::address::PAddr;
use crate::boot::BootInfo;
use crate::boot::FreeRam;
use crate::boot::Module;

pub(super) fn parse_dtb(dtb_paddr: PAddr) -> BootInfo {
    let dtb_ptr: *const u8 = paddr2vaddr(dtb_paddr).as_ptr();
    // SAFETY: The bootloader passes a valid device tree, and the dtb memory
    //         region is marked as reserved below.
    let dtb = unsafe { Dtb::parse_from_ptr(dtb_ptr) }.expect("invalid device tree");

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
            let Some(reg) = node.reg().expect("invalid memory reg") else {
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
    }
}
