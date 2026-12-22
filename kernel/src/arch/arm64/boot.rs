use core::arch::asm;
use core::arch::naked_asm;

use super::NUM_CPUS_MAX;
use super::vmspace::BOOT_L0;
use super::vmspace::BOOT_L1;
use crate::address::PAddr;
use crate::cpuvar::CpuId;
use crate::scheduler::Resched;

/// Enables Privileged Access Never (PAN), which requires LLDTR/STTR
/// instructions to access user memory from the kernel.
fn enable_pan() {
    let mmfr1: u64;
    unsafe {
        asm!("mrs {}, id_aa64mmfr1_el1", out(reg) mmfr1);
    }

    // ID_AA64MMFR1_EL1.PAN[23:20].
    if (mmfr1 >> 20) & 0xf == 0 {
        panic!("PAN is not supported by this CPU");
    }

    // Enable PAN for the boot context. CPU automatically enables PAN when
    // entering exception/IRQ handlers (SCTLR_EL1.SPAN).
    unsafe {
        asm!(".arch_extension pan", "msr pan, #1");
    }
}

extern "C" fn rust_boot(dtb_paddr: usize) -> ! {
    let dtb_paddr = PAddr::new(dtb_paddr);
    let dtb = super::dtb::parse(dtb_paddr);

    // Initialize the GIC first. console::init uses it.
    if let Some((gicd_base, gicr_base)) = super::dtb::find_gicv3(dtb) {
        super::gic::init_v3(gicd_base, gicr_base);
    } else if let Some((gicd_base, gicc_base)) = super::dtb::find_gicv2(dtb) {
        super::gic::init_v2(gicd_base, gicc_base);
    } else {
        panic!("GIC not found in the device tree");
    }

    if let Some((base, intid)) = super::dtb::find_console(dtb) {
        super::console::init(base, intid);
    }

    info!("Booting FTL...");

    super::exception::init();
    enable_pan();
    super::vmspace::switch_to_kernel();
    super::random::init(dtb);

    // Initialize the timer.
    let timer_intid = super::dtb::find_timer(dtb).expect("timer not found in the device tree");
    let rtc_base = super::dtb::find_rtc(dtb);
    super::timer::init(timer_intid, rtc_base);

    super::smp::init(dtb);

    let bootinfo = super::dtb::bootinfo_from_dtb(dtb, dtb_paddr);
    crate::boot::boot(bootinfo);
    super::thread::return_to_user(Resched::Init);
}

extern "C" fn rust_secondary_boot(cpu_id: usize) -> ! {
    let cpu_id = CpuId::new(cpu_id);

    super::exception::init();
    enable_pan();
    super::vmspace::switch_to_kernel();
    super::gic::init_secondary(cpu_id);
    super::timer::init_secondary();

    crate::boot::boot_secondary(cpu_id);
    super::thread::return_to_user(Resched::Init);
}

/// The per-CPU kernel stack size.
const KERNEL_STACK_SIZE: usize = if cfg!(debug_assertions) {
    1024 * 1024
} else {
    128 * 1024
};

/// A kernel stack. Aligned to 16 bytes for ABI.
#[repr(align(16))]
struct Stack(#[allow(dead_code)] [u8; KERNEL_STACK_SIZE]);

#[unsafe(link_section = ".bss")]
static mut KERNEL_STACKS: [Stack; NUM_CPUS_MAX] =
    [const { Stack([0; KERNEL_STACK_SIZE]) }; NUM_CPUS_MAX];

pub(super) fn kernel_stack_top(cpu_id: CpuId) -> u64 {
    let bottom = &raw const KERNEL_STACKS as usize;
    let top = bottom + (cpu_id.as_usize() + 1) * KERNEL_STACK_SIZE;
    top as u64
}

/// MAIR_EL1: Memory attributes referenced from page tables (AttrIndx).
const MAIR: u64 = (0xff << 0) // Attr0: Normal memory, write-back cacheable
    | (0x00 << 8); // Attr1: Device-nGnRnE memory

/// TCR_EL1: Translation control.
const TCR: u64 = (16 << 0) // T0SZ: 48-bit user address space (TTBR0)
    | (0b01 << 8) // IRGN0: Write-back cacheable
    | (0b01 << 10) // ORGN0: Write-back cacheable
    | (0b11 << 12) // SH0: Inner shareable
    | (0b00 << 14) // TG0: 4KiB granule
    | (16 << 16) // T1SZ: 48-bit kernel address space (TTBR1)
    | (0b01 << 24) // IRGN1: Write-back cacheable
    | (0b01 << 26) // ORGN1: Write-back cacheable
    | (0b11 << 28) // SH1: Inner shareable
    | (0b10 << 30) // TG1: 4KiB granule
    | (0b010 << 32); // IPS: 40-bit physical address space

/// SCTLR_EL1: System control.
const SCTLR: u64 = 0x3050_0800 // Reserved bits.
    | (1 << 0) // M: Enable MMU
    | (1 << 2) // C: Enable data cache
    | (1 << 12) // I: Enable instruction cache
    | (1 << 14) // DZE: Allow DC ZVA in EL0 (fast memory zero-filling)
    | (1 << 15) // UCT: Allow reading CTR_EL0 in EL0
    | (1 << 26); // UCI: Allow cache maintenance instructions in EL0

/// CNTKCTL_EL1: Timer control.
const CNTKCTL: u64 = 1 << 1; // EL0VCTEN

#[unsafe(no_mangle)]
#[unsafe(naked)]
#[unsafe(link_section = ".text.boot")]
unsafe extern "C" fn arm64_boot() -> ! {
    naked_asm!(
        // The entry point. The kernel boots from this assembly code.
        //
        // QEMU loads the kernel in the Linux arm64 Image format:
        //
        // - X0 = The physical address of the device tree.
        // - EL1, MMU off, interrupts masked.
        // - PC is in physical address.
        //
        // Important: Symbols are in the high virtual address space
        //            (KERNEL_BASE). Use PC-relative ADRP/ADD to get their
        //            physical addresses until the MMU is enabled!
        //
        // Do not touch X0 in this function: it's the argument for rust_boot.

        // Linux's arm64 Image header.
        //
        // https://docs.kernel.org/arch/arm64/booting.html
        "b 2f",                      // code0: jump to the entry point
        ".long 0",                   // code1
        ".quad 0x80000",             // text_offset
        ".quad __kernel_image_size", // image_size
        ".quad 0b0010",              // flags: little endian, 4KiB pages, 2MiB aligned base
        ".quad 0",                   // res2
        ".quad 0",                   // res3
        ".quad 0",                   // res4
        ".ascii \"ARM\\x64\"",       // magic
        ".long 0",                   // res5

        "2:",
        // Mask all interrupts, and use SP_EL1 in EL1.
        "msr daifset, #0xf",
        "msr spsel, #1",

        // Zero-clear the .bss section.
        "adrp x1, __bss",
        "add  x1, x1, :lo12:__bss",
        "adrp x2, __bss_end",
        "add  x2, x2, :lo12:__bss_end",
        "3:",
        "cmp  x1, x2",
        "b.hs 4f",
        "str  xzr, [x1], #8",
        "b    3b",
        "4:",

        // Fill the page table (L0).
        "adrp x1, {BOOT_L0}",          // X1 = physical address of BOOT_L0
        "add  x1, x1, :lo12:{BOOT_L0}",
        "adrp x2, {BOOT_L1}",          // X2 = physical address of BOOT_L1
        "add  x2, x2, :lo12:{BOOT_L1}",
        "orr  x2, x2, #3",             // Valid | Table
        "str  x2, [x1]",               // Entry 0: maps 0-512GiB

        "bl {enable_mmu}",

        // Jump to the virtual address (KERNEL_BASE).
        "ldr x1, =5f",
        "br  x1",
        "5:",

        // Initialize the stack for the bootstrap processor (BSP).
        "ldr x1, ={KERNEL_STACKS} + {KERNEL_STACK_SIZE}",
        "mov sp, x1",

        "b {rust_boot}",

        // Place immediate values here. LDR pseudo instructions load them.
        ".ltorg",
        rust_boot = sym rust_boot,
        enable_mmu = sym enable_mmu,
        KERNEL_STACKS = sym KERNEL_STACKS,
        BOOT_L0 = sym BOOT_L0,
        BOOT_L1 = sym BOOT_L1,
        KERNEL_STACK_SIZE = const KERNEL_STACK_SIZE,
    );
}

/// Enables MMU with the boot-time page table. Do not touch X0 in this function.
#[unsafe(naked)]
unsafe extern "C" fn enable_mmu() {
    naked_asm!(
        // Set up the page table.
        //
        // - TTBR0 (0x0000_xxxx_xxxx_xxxx_xxxx): identity mapping
        // - TTBR1 (0xffff_xxxx_xxxx_xxxx_xxxx): maps KERNEL_BASE
        "adrp x1, {BOOT_L0}",
        "add  x1, x1, :lo12:{BOOT_L0}",
        "msr ttbr0_el1, x1",
        "msr ttbr1_el1, x1",
        "ldr x1, ={MAIR}",
        "msr mair_el1, x1",
        "ldr x1, ={TCR}",
        "msr tcr_el1, x1",
        "ldr x1, ={CNTKCTL}",
        "msr cntkctl_el1, x1",

        // Allow FP/SIMD in EL0/EL1.
        "mov x1, #(3 << 20)", // CPACR_EL1.FPEN
        "msr cpacr_el1, x1",
        "isb",

        // Flush TLB. It may have garbage after the CPU is turned on.
        "tlbi vmalle1",
        "dsb nsh",
        "isb",

        // Enable MMU.
        "ldr x1, ={SCTLR}",
        "msr sctlr_el1, x1",
        "isb",
        "ret",

        ".ltorg",
        BOOT_L0 = sym BOOT_L0,
        MAIR = const MAIR,
        TCR = const TCR,
        SCTLR = const SCTLR,
        CNTKCTL = const CNTKCTL,
    );
}

#[unsafe(naked)]
pub(super) unsafe extern "C" fn arm64_secondary_boot() -> ! {
    naked_asm!(
        // The entry point of secondary CPUs.
        //
        // - X0 = CPU ID.
        // - EL1, MMU off, interrupts masked.
        // - PC is in physical address.
        "msr spsel, #1",
        "bl {enable_mmu}",

        // Jump to the virtual address (KERNEL_BASE).
        "ldr x1, =2f",
        "br  x1",
        "2:",

        // SP = KERNEL_STACKS + (CPU ID + 1) * KERNEL_STACK_SIZE
        "ldr x1, ={KERNEL_STACKS} + {KERNEL_STACK_SIZE}",
        "ldr x2, ={KERNEL_STACK_SIZE}",
        "madd x1, x0, x2, x1",
        "mov sp, x1",

        "b {rust_secondary_boot}",

        // Place immediate values here. LDR pseudo instructions load them.
        ".ltorg",
        rust_secondary_boot = sym rust_secondary_boot,
        enable_mmu = sym enable_mmu,
        KERNEL_STACKS = sym KERNEL_STACKS,
        KERNEL_STACK_SIZE = const KERNEL_STACK_SIZE,
    );
}
