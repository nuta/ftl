//! Virtio device driver (legacy).
//!
//! # References
//!
//! Latest but very long:
//! <https://docs.oasis-open.org/virtio/virtio/v1.3/csd01/virtio-v1.3-csd01.html>
//!
//! Old but covers legacy + PCI concisely:
//! <https://ozlabs.org/~rusty/virtio-spec/virtio-0.9.5.pdf>

#![no_std]

extern crate alloc;

pub mod probe;
pub mod transport;
pub mod virtio_mmio;
pub mod virtqueue;

#[cfg(target_arch = "x86_64")]
pub mod virtio_pci;

pub use probe::Transport;
pub use transport::DeviceType;
pub use transport::Error;
pub use transport::IsrStatus;
pub use transport::VirtioTransport;
pub use virtio_mmio::MmioError;
pub use virtio_mmio::VirtioMmio;
#[cfg(target_arch = "x86_64")]
pub use virtio_pci::VirtioPci;
pub use virtqueue::ChainEntry;
pub use virtqueue::VirtQueue;
