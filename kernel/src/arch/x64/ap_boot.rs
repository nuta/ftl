use core::arch::asm;
use core::arch::naked_asm;
use core::arch::x86_64::__cpuid;
use core::ops::Range;
use core::sync::atomic::AtomicU64;
use core::sync::atomic::Ordering;
use core::sync::atomic::fence;

use ftl_types::time::Duration;

use super::MIN_PAGE_SIZE;
use super::boot::KERNEL_STACK_SIZE;
use super::get_cpuvar;
use super::local_apic::ApicId;
use super::local_apic::Ipi;
use super::paddr2vaddr;
use super::smp::find_cpu_id;
use super::smp::get_apic_id;
use super::smp::num_all_cpus;
use super::timer::monotime_read;
use super::vmspace::BOOT_PML4;
use super::vmspace::KERNEL_BASE;
use crate::address::PAddr;
use crate::cpuvar::CpuId;
use crate::memory::PAGE_ALLOCATOR;
use crate::memory::PageType;
use crate::scheduler::Resched;

const TRAMPOLINE_PADDR: usize = 0x8000;

/// The kernel stack tops (initial RSP) for APs, indexed by local APIC ID.
static AP_STACK_TOPS: [AtomicU64; u8::MAX as usize + 1] =
    [const { AtomicU64::new(0) }; u8::MAX as usize + 1];

#[unsafe(naked)]
unsafe extern "C" fn ap_trampoline() -> ! {
    naked_asm!(
        // The entry point of application processors (APs).
        //
        // - IP = TRAMPOLINE_PADDR
        // - 16-bit real mode
        // - Paging disabled
        //
        // This code is copied to TRAMPOLINE_PADDR. To get an address of a
        // label, use `{trampoline_base} + (label - 2b)` where (label - 2b) is
        // the offset from the start of the trampoline.
        ".code16",
        "2:",
        "cli",
        "cld",
        "xor ax, ax",
        "mov ds, ax",
        "mov es, ax",
        "mov ss, ax",

        // Load the temporary GDT.
        ".set .Lap_trampoline_gdtr, 6f - 2b",
        "lgdtd [{trampoline_base} + .Lap_trampoline_gdtr]",

        // Enter the protected mode.
        "mov eax, cr0",
        "or eax, 1",
        "mov cr0, eax",

        // jmp 0x18:<label 3> to switch to 32-bit code segment.
        ".byte 0x66, 0xea",
        ".long {trampoline_base} + 3f - 2b",
        ".word 0x18",

        // 32-bit protected mode from now on.
        ".code32",
        "3:",
        "mov ax, 0x10",
        "mov ds, eax",
        "mov es, eax",
        "mov ss, eax",

        // Enable CPU features.
        "mov eax, cr4",
        "or eax, (1 << 5) | (1 << 7)", // PAE, global page
        "mov cr4, eax",

        // Use the boot-time page table (identity mapping).
        "lea eax, [{pml4} - {kernel_base}]",
        "mov cr3, eax",

        // Enable Long Mode.
        "mov ecx, 0xc0000080",
        "rdmsr",
        "or eax, (1 << 8) | (1 << 11)", // Long mode, NX
        "wrmsr",

        // Enable paging.
        "mov eax, cr0",
        "or eax, (1 << 31) | (1 << 16)", // Paging, write protection
        "mov cr0, eax",

        // jmp 0x08:<label 4> to switch to 64-bit code segment.
        ".byte 0xea",
        ".long {trampoline_base} + 4f - 2b",
        ".word 0x08",

        // 64-bit mode from now on.
        ".code64",
        "4:",
        "xor ax, ax",
        "mov ds, eax",
        "mov es, eax",
        "mov fs, eax",
        "mov gs, eax",
        "mov ss, eax",

        // Switch to the kernel stack allocated by BSP (AP_STACK_TOPS).
        "mov eax, 1",
        "cpuid",
        "shr ebx, 24",
        "movabs rax, offset {ap_stack_tops}",
        "mov rax, [rax + rbx * 8]",
        "mov rsp, rax",
        "mov rdi, rax",

        // Align the stack to 16 bytes.
        "sub rsp, 8",

        // Jump to the kernel entry point.
        "movabs rax, offset {entry}",
        "jmp rax",

        // The GDT for the trampoline.
        ".align 8",
        "5:",
        ".quad 0",                  // 0x00: null segment
        ".quad 0x00af9a000000ffff", // 0x08: 64-bit code segment
        ".quad 0x00cf92000000ffff", // 0x10: data segment
        ".quad 0x00cf9a000000ffff", // 0x18: 32-bit code segment

        // GDTR.
        "6:",
        ".word 6b - 5b - 1",
        ".long {trampoline_base} + 5b - 2b",
        trampoline_base = const TRAMPOLINE_PADDR,
        kernel_base = const KERNEL_BASE,
        pml4 = sym BOOT_PML4,
        ap_stack_tops = sym AP_STACK_TOPS,
        entry = sym rust_ap_boot,
    )
}

pub(super) fn trampoline_region() -> Range<PAddr> {
    PAddr::new(TRAMPOLINE_PADDR)..PAddr::new(TRAMPOLINE_PADDR + MIN_PAGE_SIZE)
}

extern "C" fn rust_ap_boot(stack_top: u64) -> ! {
    let apic_id = ApicId::new((__cpuid(1).ebx >> 24) as u8);
    let Some(cpu_id) = find_cpu_id(apic_id) else {
        halt_cpu();
    };

    super::boot::init_cpu(cpu_id, stack_top);
    crate::boot::boot_secondary(cpu_id);
    super::thread::return_to_user(Resched::Init);
}

fn halt_cpu() -> ! {
    loop {
        unsafe { asm!("cli", "hlt", options(nostack)) };
    }
}

/// Spins until the duration elapses.
fn busy_wait(duration: Duration) {
    let started_at = monotime_read();
    loop {
        let Some(elapsed) = monotime_read().duration_since(started_at) else {
            continue;
        };

        if elapsed >= duration {
            break;
        }

        core::hint::spin_loop();
    }
}

pub fn start_secondary_cpus() {
    // Copy the trampoline code to TRAMPOLINE_PADDR.
    let src = ap_trampoline as *const u8;
    let dst = paddr2vaddr(PAddr::new(TRAMPOLINE_PADDR)).as_mut_ptr::<u8>();
    unsafe { core::ptr::copy_nonoverlapping(src, dst, MIN_PAGE_SIZE) };

    // Allocate kernel stacks for APs.
    let mut num_cpus = 1;
    for i in 1..num_all_cpus() {
        let Some(stack) = PAGE_ALLOCATOR.alloc(KERNEL_STACK_SIZE, PageType::Dirty) else {
            warn!("failed to allocate a kernel stack for CPU #{i}");
            break;
        };

        let stack_top = paddr2vaddr(stack).as_usize() + KERNEL_STACK_SIZE;
        let apic_id = get_apic_id(CpuId::new(i));
        AP_STACK_TOPS[apic_id.as_u8() as usize].store(stack_top as u64, Ordering::Relaxed);
        num_cpus += 1;
    }

    // Make the AP_STACK_TOPS writes visible to APs.
    fence(Ordering::SeqCst);

    // Send an init IPI to the secondary CPUs.
    let local_apic = &get_cpuvar().arch.local_apic;
    for i in 1..num_cpus {
        let apic_id = get_apic_id(CpuId::new(i));
        local_apic.send_ipi(apic_id, Ipi::Init);
    }

    // Wait for the secondary CPUs to initialize.
    busy_wait(Duration::from_millis(10));

    // Send a startup IPI to the secondary CPUs.
    for i in 1..num_cpus {
        let apic_id = get_apic_id(CpuId::new(i));
        local_apic.send_ipi(apic_id, Ipi::Startup(PAddr::new(TRAMPOLINE_PADDR)));
    }
}
