#![cfg_attr(target_os = "none", no_std)]
#![no_main]
#![feature(arbitrary_self_types)]
#![feature(derive_coerce_pointee)]
#![feature(allocator_ext)]

extern crate alloc;

#[macro_use]
mod print;

mod address;
mod arch;
mod blk;
mod boot;
mod console;
mod cpuvar;
mod driver;
mod handle;
mod hspace;
mod loader;
mod memory;
mod nic;
mod panic;
mod poll;
mod quota;
mod random;
mod scheduler;
mod shared_ref;
mod syscall;
mod thread;
mod timer;
mod vmobject;
mod vmspace;
