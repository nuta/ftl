use core::arch::asm;

use ftl_crypto::chacha20::ChaCha20;
use ftl_dtb_parser::Dtb;
use ftl_utils::spinlock::SpinLock;

enum Source {
    Rndr,
    ChaCha20(ChaCha20),
}

static SOURCE: SpinLock<Source> = SpinLock::new(Source::Rndr);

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

fn rndr_fill(buf: &mut [u8]) {
    for chunk in buf.chunks_mut(8) {
        let bytes = rndr().to_ne_bytes();
        chunk.copy_from_slice(&bytes[..chunk.len()]);
    }
}

pub fn random_read(buf: &mut [u8]) {
    let mut source = SOURCE.lock();
    match &mut *source {
        Source::Rndr => rndr_fill(buf),
        Source::ChaCha20(rng) => rng.fill(buf),
    }
}

fn is_rndr_supported() -> bool {
    // RNDR is not supported if ID_AA64ISAR0_EL1.RNDR[63:60] == 0.
    let isar0: u64;
    unsafe {
        asm!("mrs {}, id_aa64isar0_el1", out(reg) isar0);
    }

    isar0 >> 60 != 0
}

fn find_source(dtb: Dtb<'static>) -> Option<Source> {
    if is_rndr_supported() {
        return Some(Source::Rndr);
    }

    let seed = super::dtb::find_rng_seed(dtb)?;
    let rng = ChaCha20::from_seed(seed)?;
    Some(Source::ChaCha20(rng))
}

pub(super) fn init(dtb: Dtb<'static>) {
    let Some(source) = find_source(dtb) else {
        panic!("no random source: RNDR or rng-seed in the device tree is required");
    };

    *SOURCE.lock() = source;
}
