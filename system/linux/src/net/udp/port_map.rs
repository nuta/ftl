use alloc::sync::Arc;
use alloc::sync::Weak;
use alloc::vec::Vec;
use core::hash::BuildHasher;
use core::net::Ipv4Addr;

use ftl_types::error::ErrorCode;
use hashbrown::HashMap;

use super::rx_queue::RxQueue;
use crate::net::ipv4::Endpoint;
use crate::net::tcpip::BindGuard;
use crate::types::errno::Errno;

struct Entry {
    bind_guard: Arc<BindGuard>,
    /// Sockets connected to a remote. They only receive packets from it.
    connected: HashMap<Endpoint, Arc<RxQueue>>,
    /// Sockets which receive packets from any other remotes.
    unconnected: Vec<Arc<RxQueue>>,
}

impl Entry {
    fn new(bind_guard: Arc<BindGuard>) -> Self {
        Self {
            bind_guard,
            connected: HashMap::new(),
            unconnected: Vec::new(),
        }
    }

    fn is_empty(&self) -> bool {
        self.connected.is_empty() && self.unconnected.is_empty()
    }

    /// Adds an unconnected socket to the entry.
    fn add(&mut self, rx_queue: Arc<RxQueue>) -> Result<(), ErrorCode> {
        self.unconnected
            .try_reserve(1)
            .map_err(|_| ErrorCode::OutOfMemory)?;
        self.unconnected.push(rx_queue);
        Ok(())
    }

    /// Removes a socket from the entry.
    fn remove(&mut self, rx_queue: &RxQueue) {
        match rx_queue.peer() {
            Some(peer) => {
                self.connected.remove(&peer);
            }
            None => {
                self.unconnected
                    .retain(|other| !core::ptr::eq(Arc::as_ptr(other), rx_queue));
            }
        }
    }
}

/// UDP sockets bound to each port.
///
/// Each port may map to multiple sockets if they share it with `SO_REUSEPORT`.
pub struct UdpPortMap {
    ports: HashMap<u16, Entry>,
    /// Ports bound with `SO_REUSEPORT`.
    shared_ports: HashMap<u16, Weak<BindGuard>>,
}

impl UdpPortMap {
    pub fn new() -> Self {
        Self {
            ports: HashMap::new(),
            shared_ports: HashMap::new(),
        }
    }

    pub fn is_bound(&self, port: u16) -> bool {
        match self.ports.get(&port) {
            Some(udp_port) => !udp_port.is_empty(),
            None => false,
        }
    }

    /// Returns the port if it's already bound with `SO_REUSEPORT`.
    pub fn find_shared(&self, ip: Ipv4Addr, port: u16) -> Option<Arc<BindGuard>> {
        let bind_guard = self.shared_ports.get(&port)?.upgrade()?;
        if bind_guard.ip() != ip {
            return None;
        }

        Some(bind_guard)
    }

    /// Allows other `SO_REUSEPORT` sockets to bind the same port.
    pub fn share(&mut self, bind_guard: &Arc<BindGuard>) {
        let weak = Arc::downgrade(bind_guard);
        self.shared_ports.insert(bind_guard.port(), weak);
    }

    /// Adds an unconnected socket.
    pub fn add(
        &mut self,
        bind_guard: &Arc<BindGuard>,
        rx_queue: Arc<RxQueue>,
    ) -> Result<(), ErrorCode> {
        let port = bind_guard.port();
        let udp_port = self
            .ports
            .entry(port)
            .or_insert_with(|| Entry::new(bind_guard.clone()));

        let result = udp_port.add(rx_queue);
        if udp_port.is_empty() {
            self.ports.remove(&port);
        }

        result
    }

    /// Connects a socket to `remote`.
    pub fn connect(
        &mut self,
        port: u16,
        remote: Endpoint,
        rx_queue: Arc<RxQueue>,
    ) -> Result<(), Errno> {
        let Some(udp_port) = self.ports.get_mut(&port) else {
            return Err(Errno::EINVAL);
        };

        if let Some(other) = udp_port.connected.get(&remote) {
            if Arc::ptr_eq(other, &rx_queue) {
                // Already connected to the remote.
                return Ok(());
            }

            return Err(Errno::EADDRINUSE);
        }

        udp_port
            .connected
            .try_reserve(1)
            .map_err(|_| Errno::ENOMEM)?;

        // The socket may be connected to another remote. Remove it before
        // updating the peer.
        udp_port.remove(&rx_queue);
        rx_queue.connect(remote);
        udp_port.connected.insert(remote, rx_queue);
        Ok(())
    }

    pub fn remove(&mut self, port: u16, rx_queue: &RxQueue) {
        let Some(udp_port) = self.ports.get_mut(&port) else {
            return;
        };

        udp_port.remove(rx_queue);
        if udp_port.is_empty() {
            self.ports.remove(&port);
        }
    }

    /// Routes a packet from `remote` to a socket.
    pub fn route(&self, local_ip: u32, port: u16, remote: Endpoint) -> Option<Arc<RxQueue>> {
        let udp_port = self.ports.get(&port)?;
        if !udp_port.bind_guard.accepts(local_ip) {
            return None;
        }

        // Search for a socket that is connected to the remote.
        if let Some(rx_queue) = udp_port.connected.get(&remote) {
            return Some(rx_queue.clone());
        }

        // This is a new remote. Hash it to pick a socket.
        let hash = self.ports.hasher().hash_one(remote) as usize;
        let index = hash.checked_rem(udp_port.unconnected.len())?;
        udp_port.unconnected.get(index).cloned()
    }
}
