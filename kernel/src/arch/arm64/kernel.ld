ENTRY(arm64_boot)

KERNEL_BASE = 0xffff000000000000;

SECTIONS {
    /* The offset is defined as "text_offset" in boot.rs. */
    . = 0x40080000 + KERNEL_BASE;
    __kernel_memory = .;

    .text : AT(ADDR(.text) - KERNEL_BASE) {
        KEEP(*(.text.boot));
        *(.text .text.*);
    }

    . = ALIGN(16);
    .rodata : AT(ADDR(.rodata) - KERNEL_BASE) {
        *(.rodata .rodata.*);
    }

    . = ALIGN(16);
    .data : AT(ADDR(.data) - KERNEL_BASE) {
        *(.data .data.*);
    }

    . = ALIGN(16);
    .bss : AT(ADDR(.bss) - KERNEL_BASE) {
        __bss = .;
        *(.bss .bss.*);
        . = ALIGN(16);
        __bss_end = .;
    }

    __kernel_memory_end = .;
    __kernel_image_size = __kernel_memory_end - __kernel_memory;
}
