use core::slice;

use ftl_types::thread::ExitReason;

unsafe extern "Rust" {
    fn main(cmdline: &[u8]);
}

pub(crate) unsafe extern "C" fn start_main(cmdline_ptr: *const u8, len: usize) {
    // SAFETY: The kernel placed these bytes in the initial thread's stack.
    unsafe {
        let cmdline = slice::from_raw_parts(cmdline_ptr, len);
        main(cmdline);
    }

    crate::thread::exit(ExitReason::Success);
}
