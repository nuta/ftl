use core::arch::asm;

pub fn idle() {
    unsafe {
        asm!(
            // Wait for an interrupt with IRQs masked, that is, the CPU doesn't
            // jump to the handler here.
            //
            // Unlike x64 where STI;HLT guaranteed to be atomic, Arm64 needs to
            // wait-then-unmask not to lose interrupts.
            "wfi",

            // There is a pending IRQ.
            "msr daifclr, #2", // Unmask IRQs.
            "isb",             // CPU jumps to the handler for the pending IRQ
                               // here, and returns here.
            "msr daifset, #2", // Mask IRQs again.
            options(nostack)
        );
    }
}
