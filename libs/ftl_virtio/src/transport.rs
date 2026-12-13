use ftl_driver::env::Env;

use crate::virtqueue::VirtQueue;

/// The type of virtio device to probe for.
///
/// The value is the device ID defined in <https://docs.oasis-open.org/virtio/virtio/v1.4/cs01/virtio-v1.4-cs01.html#x1-2690005>.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u16)]
pub enum DeviceType {
    Network = 1,
    Block = 2,
    Scsi = 8,
}

#[derive(Debug)]
pub enum Error {
    BadQueueSize(u32),
    QueueInUse,
    TooHighPAddr,
    AllocFailed,
    FeaturesNotAccepted,
}

pub struct IsrStatus(pub(crate) u8);

impl IsrStatus {
    pub fn virtqueue_updated(&self) -> bool {
        self.0 & 1 != 0
    }
}

pub trait VirtioTransport: Send + Sync {
    fn acknowledge(&self, env: &dyn Env);

    fn read_device_features(&self, env: &dyn Env) -> u32;

    fn write_guest_features(&self, env: &dyn Env, guest_features: u32) -> Result<(), Error>;

    fn is_modern(&self) -> bool;

    fn driver_ok(&self, env: &dyn Env);

    fn setup_virtqueue<C>(&self, env: &dyn Env, queue_index: u16) -> Result<VirtQueue<C>, Error>;

    fn read_device_config8(&self, env: &dyn Env, offset: u16) -> u8;

    fn read_device_config<const N: usize>(&self, env: &dyn Env, offset: u16) -> [u8; N] {
        let mut buf = [0; N];
        for i in 0..N {
            buf[i] = self.read_device_config8(env, offset + i as u16);
        }

        buf
    }

    fn read_isr(&self, env: &dyn Env) -> IsrStatus;

    fn notify<C>(&self, env: &dyn Env, virtqueue: &VirtQueue<C>);
}
