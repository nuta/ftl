use crate::device::Device;
use crate::dma::DmaBuf;
use crate::env::Env;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    TxFull,
    HeadroomTooSmall,
    HeadroomTooLarge,
    RxEmpty,
    RxFull,
    BadDevice,
}

#[derive(Debug)]
pub enum Event {
    /// The TX queue has room to send a packet.
    TxAvailable,
    /// The RX queue has a packet available.
    RxAvailable,
}

pub trait Notifier: Send + Sync {
    fn notify(&self, event: Event);
}

pub trait Driver: Send + Sync {
    type Notifier: Notifier;

    /// Initializes the device.
    ///
    /// Returns `None` if the device is not supported.
    fn probe(env: &dyn Env, device: &Device) -> Option<Self>
    where
        Self: Sized;

    /// Reads the MAC address.
    fn mac_address(&self) -> &[u8; 6];

    /// Tries to send a packet.
    ///
    /// If the device's TX queue is full, returns [`Error::TxFull`].
    fn try_send(
        &self,
        env: &dyn Env,
        header_buf: DmaBuf,
        headroom: usize,
        payload_buf: Option<DmaBuf>,
    ) -> Result<(), (DmaBuf, Option<DmaBuf>, Error)>;

    /// Provides an RX buffer to receive a packet.
    ///
    /// The device may not use it until [`Self::notify_rx`] is called.
    fn provide(&self, env: &dyn Env, buf: DmaBuf) -> Result<(), (Error, DmaBuf)>;

    /// Notifies the device of the provided RX buffers.
    fn notify_rx(&self, env: &dyn Env);

    /// Tries to pop a packet `(buf, headroom, len)` from the RX queue.
    ///
    /// If the queue is empty, returns [`Error::RxEmpty`].
    fn try_receive(&self, env: &dyn Env) -> Result<(DmaBuf, usize, usize), Error>;

    /// Subscribes to TX events.
    ///
    /// The device driver will notify the notifier when the TX queue has room to send
    /// a packet.
    fn subscribe_tx(&self, notifier: Self::Notifier) -> Result<(), Error>;

    /// Subscribes to RX events.
    ///
    /// The device driver will notify the notifier when a packet is received.
    fn subscribe_rx(&self, notifier: Self::Notifier) -> Result<(), Error>;

    /// Handles an interrupt.
    fn handle_interrupt(&self, env: &dyn Env);
}
