use core::arch::asm;
use core::arch::naked_asm;
use core::arch::x86_64::__cpuid;
use core::arch::x86_64::__cpuid_count;

use super::multiboot;
use super::pvh;
use super::thread::MXCSR_INIT;
use super::thread::XSTATE_MASK;
use super::vmspace::BOOT_PDPT;
use super::vmspace::BOOT_PML4;
use super::vmspace::KERNEL_BASE;
use crate::address::PAddr;
use crate::cpuvar::CpuId;
use crate::scheduler::Resched;

extern "C" fn rust_boot(multiboot_magic: u32, start_info: u32) -> ! {
    super::console::init();

    // SeaBIOS prints an escape sequence which disables line wrapping, and messes up
    // your terminal. Revert it.
    println!("\x1b[?7h");

    info!("Booting FTL...");
    check_cpu_features();
    super::idt::init();
    let stack_top = &raw const BSP_STACK as u64 + KERNEL_STACK_SIZE as u64;
    init_cpu(CpuId::BSP, stack_top);
    super::pic::init();
    super::mp_table::init();
    super::console::enable_irq();
    super::timer::init();

    let mut bootinfo = if multiboot_magic == 0x36d76289 {
        multiboot::parse_multiboot2_info(PAddr::new(start_info as usize))
    } else {
        pvh::parse_start_info(PAddr::new(start_info as usize))
    };

    let trampoline = super::ap_boot::trampoline_region();
    for region in bootinfo.reserved_regions.as_slice() {
        if region.start < trampoline.end && trampoline.start < region.end {
            panic!(
                "AP trampoline overlaps a reserved region: {} - {}",
                region.start, region.end
            );
        }
    }

    bootinfo
        .reserved_regions
        .try_push(trampoline)
        .expect("too many reserved regions");

    crate::boot::boot(bootinfo);
    super::thread::return_to_user(Resched::Init);
}

pub(super) fn init_cpu(cpu_id: CpuId, stack_top: u64) {
    enable_smep();
    enable_smap();
    enable_fsgsbase();
    enable_sse();
    super::gdt::init(cpu_id, stack_top);
    super::idt::load();
    super::syscall::init();
}

fn check_cpu_features() {
    if __cpuid(0).eax < 0xd || __cpuid(0x8000_0000).eax < 0x8000_0001 {
        panic!("CPUID leaves not supported");
    }

    let leaf1 = __cpuid(1);
    let leaf7 = __cpuid_count(7, 0);
    let leafd = __cpuid_count(0xd, 1);
    let ext1 = __cpuid(0x8000_0001);
    let features = [
        ("xsave", leaf1.ecx & (1 << 26)),
        ("avx", leaf1.ecx & (1 << 28)),
        ("rdrand", leaf1.ecx & (1 << 30)),
        ("fsgsbase", leaf7.ebx & (1 << 0)),
        ("smep", leaf7.ebx & (1 << 7)),
        ("smap", leaf7.ebx & (1 << 20)),
        ("xsaveopt", leafd.eax & (1 << 0)),
        ("rdtscp", ext1.edx & (1 << 27)),
    ];

    for (name, supported) in features {
        if supported == 0 {
            panic!("CPU feature not supported: {name}");
        }
    }
}

fn enable_smep() {
    // TODO: Merge with enable_fsgsbase?
    unsafe {
        asm!(
            "mov rax, cr4",
            "or rax, 1 << 20",
            "mov cr4, rax",
            out("rax") _,
        );
    }
}

fn enable_smap() {
    // TODO: Merge with enable_fsgsbase?
    unsafe {
        asm!(
            "mov rax, cr4",
            "or rax, 1 << 21",
            "mov cr4, rax",
            out("rax") _,
        );
    }
}

fn enable_fsgsbase() {
    unsafe {
        asm!(
            "mov rax, cr4",
            "or rax, 1 << 16",
            "mov cr4, rax",
            out("rax") _,
        );
    }
}

fn enable_sse() {
    unsafe {
        asm!(
            // Do not cause #UD when executing FPU/SSE instructions.
            "mov rax, cr0",
            "and rax, ~((1 << 2) | (1 << 3))", // Clear EM and TS
            "or  rax, 1 << 1",
            "mov cr0, rax",

            // Enable FPU/SSE instructions.
            "mov rax, cr4",
            "or  rax, (1 << 9) | (1 << 10) | (1 << 18)", // OSFXSR | OSXMMEXCPT | OSXSAVE
            "mov cr4, rax",

            // Enable the selected XSTATE features.
            "mov ecx, 0", // XCR0
            "mov eax, {xstate_mask_lo}",
            "mov edx, {xstate_mask_hi}",
            "xsetbv",

            // Initialize FPU.
            "fninit",
            "ldmxcsr [{mxcsr}]",
            xstate_mask_lo = const XSTATE_MASK & 0xffff_ffff,
            xstate_mask_hi = const XSTATE_MASK >> 32,
            mxcsr = in(reg) &MXCSR_INIT,
            out("rax") _,
            out("rcx") _,
            out("rdx") _,
        );
    }
}

/// The per-CPU kernel stack size.
pub(super) const KERNEL_STACK_SIZE: usize = if cfg!(debug_assertions) {
    1024 * 1024
} else {
    128 * 1024
};

/// A kernel stack. Aligned to 16 bytes for ABI.
#[repr(align(16))]
struct Stack(#[allow(dead_code)] [u8; KERNEL_STACK_SIZE]);

#[unsafe(link_section = ".bss")]
static mut BSP_STACK: Stack = Stack([0; KERNEL_STACK_SIZE]);

#[unsafe(no_mangle)]
#[unsafe(naked)]
unsafe extern "C" fn x64_boot() -> ! {
    naked_asm!(
        // The entry point. The kernel boots from this assembly code.
        //
        // This boot code supports 2 boot protocols:
        //
        // - PVH boot protocol: EBX = HvmStartInfo
        // - Multiboot2 boot protocol: EBX = Multiboot2BootInfoHeader
        //
        // In both protocols, the CPU is in the following state:
        //
        // - 32-bit protected mode
        // - paging disabled
        // - EIP is in physical address
        //
        // Important: Symbols are in the high virtual address space
        //            (KERNEL_BASE). Be careful when using symbols!
        ".code32",
        "cli",
        "cld",

        // Prepare the arguments for rust_boot. Do not touch EDI/ESI in this function!
        "mov edi, eax", // multiboot2 magic
        "mov esi, ebx", // Multiboot2BootInfoHeader or HvmStartInfo

        // Initialize the stack for this bootstrap processor (BSP).
        "lea esp, [{BSP_STACK_BOTTOM} + {KERNEL_STACK_SIZE} - {KERNEL_BASE}]",

        // Enable CPU features.
        "mov eax, cr4",
        "or  eax, 1 << 5 | 1 << 7", // PAE, Global page
        "mov cr4, eax",

        // Fill the page table (PML4).
        "lea ebx, [{BOOT_PML4} - {KERNEL_BASE}]", // EBX = physical address of BOOT_PML4
        "lea eax, [{BOOT_PDPT} - {KERNEL_BASE}]", // EAX = physical address of BOOT_PDPT
        "or  eax, 1 << 0 | 1 << 1",             // PTE_V | PTE_W
        "mov [ebx], eax",                       // Entry 0: maps 0 (identity mapping for x64_boot)
        "mov [ebx + 256 * 8], eax",             // Entry 256: maps KERNEL_BASE

        // Set the page table.
        "mov cr3, ebx",

        // Enable Long Mode.
        "mov ecx, 0xc0000080", // EFER MSR
        "rdmsr",
        "or eax, 1 << 8 | 1 << 11", // Long Mode Enable, NX bit enable
        "wrmsr",

        // Enable paging.
        "mov eax, cr0",
        "or eax, 1 << 31 | 1 << 16", // Paging, write protection
        "mov cr0, eax",

        // Prepare for RETF.
        "push 8",
        "lea eax, [2f - {KERNEL_BASE}]",
        "push eax",

        // Enter long mode.
        "lgdt [boot_gdtr - {KERNEL_BASE}]",
        "retf",

        // 64-bit mode from now on (still at physical addresses).
        ".code64",
        "2:",
        "mov ax, 0",
        "mov ds, ax",
        "mov es, ax",
        "mov fs, ax",
        "mov gs, ax",
        "mov ss, ax",

        // Get the physical addresses of main and the stack.
        "lea rax, [{pvh_main} - {KERNEL_BASE}]",
        "lea rsp, [{BSP_STACK_BOTTOM} + {KERNEL_STACK_SIZE} - {KERNEL_BASE}]",

        // Convert them into virtual addresses.
        "mov rbx, {KERNEL_BASE}",
        "or  rax, rbx",
        "or  rsp, rbx",

        // Align the stack to 16 bytes.
        "sub rsp, 8",

        // Jump to pvh_main.
        "jmp rax",

        // The ELF note for PVH boot protocol.
        ".pushsection .note.pvh, \"a\", @note",
        ".long 4",                        // n_namesz (4 bytes)
        ".long 4",                        // n_descsz (4 bytes)
        ".long 18",                       // n_type (XEN_ELFNOTE_PHYS32_ENTRY)
        ".asciz \"Xen\"",                 // name
        ".long x64_boot - {KERNEL_BASE}", // desc (physical address of the entry point)
        ".popsection",

        pvh_main = sym rust_boot,
        BSP_STACK_BOTTOM = sym BSP_STACK,
        BOOT_PML4 = sym BOOT_PML4,
        BOOT_PDPT = sym BOOT_PDPT,
        KERNEL_STACK_SIZE = const KERNEL_STACK_SIZE,
        KERNEL_BASE = const KERNEL_BASE,
    );
}
