#[cfg(all(target_os = "none", target_arch = "x86_64"))]
pub mod x64;

#[cfg(all(target_os = "none", target_arch = "aarch64"))]
pub mod arm64;

#[cfg(not(target_os = "none"))]
pub mod host;

#[cfg(all(target_os = "none", target_arch = "aarch64"))]
pub use arm64::*;
#[cfg(not(target_os = "none"))]
pub use host::*;
#[cfg(all(target_os = "none", target_arch = "x86_64"))]
pub use x64::*;
