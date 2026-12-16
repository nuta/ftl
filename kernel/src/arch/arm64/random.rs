use core::arch::asm;

fn rndr() -> u64 {
    loop {
        let value: u64;
        let ok: u64;
        unsafe {
            asm!(
                "mrs {value}, s3_3_c2_c4_0", // RNDR
                "cset {ok}, ne",             // Z=0 if succeeded
                value = out(reg) value,
                ok = out(reg) ok,
                options(nomem, nostack),
            );
        }

        if ok != 0 {
            return value;
        }

        core::hint::spin_loop();
    }
}

pub fn random_read(buf: &mut [u8]) {
    for chunk in buf.chunks_mut(8) {
        let bytes = rndr().to_ne_bytes();
        chunk.copy_from_slice(&bytes[..chunk.len()]);
    }
}

pub(super) fn init() {
    // RNDR is not supported if ID_AA64ISAR0_EL1.RNDR[63:60] == 0.
    let isar0: u64;
    unsafe {
        asm!("mrs {}, id_aa64isar0_el1", out(reg) isar0);
    }

    if isar0 >> 60 == 0 {
        panic!("RNDR is not supported by this CPU (hint: use -cpu max in QEMU)");
    }
}
