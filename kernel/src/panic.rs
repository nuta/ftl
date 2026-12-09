#[cfg(target_os = "none")]
#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    use core::fmt::Write;
    writeln!(crate::print::Printer, "kernel panic: {info}").ok();
    loop {}
}
