use alloc::sync::Arc;
use alloc::sync::Weak;
use alloc::vec::Vec;
use core::hash::BuildHasher;
use core::net::Ipv4Addr;

use ftl_types::error::ErrorCode;
use hashbrown::HashMap;

use super::listener::TcpListener;
use crate::net::ipv4::Endpoint;
use crate::net::tcpip::BindGuard;

struct BoundPort {
    bind_guard: Weak<BindGuard>,
    /// True if it's bound with `SO_REUSEPORT`.
    reuse_port: bool,
}

/// TCP listeners on each port.
///
/// Each port may map to multiple listeners if they share it with `SO_REUSEPORT`.
pub struct TcpListenerMap {
    listeners: HashMap<u16, Vec<Arc<TcpListener>>>,
    bound_ports: HashMap<u16, BoundPort>,
}

impl TcpListenerMap {
    pub fn new() -> Self {
        Self {
            listeners: HashMap::new(),
            bound_ports: HashMap::new(),
        }
    }

    pub fn is_bound(&self, port: u16) -> bool {
        match self.listeners.get(&port) {
            Some(listeners) => !listeners.is_empty(),
            None => false,
        }
    }

    /// Returns the port if it's already bound with `SO_REUSEPORT`.
    pub fn find_shared(&self, ip: Ipv4Addr, port: u16) -> Option<Arc<BindGuard>> {
        let bound_port = self.bound_ports.get(&port)?;
        if !bound_port.reuse_port {
            return None;
        }

        let bind_guard = bound_port.bind_guard.upgrade()?;
        if bind_guard.ip() != ip {
            return None;
        }

        Some(bind_guard)
    }

    pub fn add_bound_port(&mut self, bind_guard: &Arc<BindGuard>, reuse_port: bool) {
        let bound_port = BoundPort {
            bind_guard: Arc::downgrade(bind_guard),
            reuse_port,
        };
        self.bound_ports.insert(bind_guard.port(), bound_port);
    }

    pub fn find_reusable(&self, ip: Ipv4Addr, port: u16) -> Option<Arc<BindGuard>> {
        if self.is_bound(port) {
            // The port is already bound by another listener.
            return None;
        }

        let bound_port = self.bound_ports.get(&port)?;
        let bind_guard = bound_port.bind_guard.upgrade()?;
        if bind_guard.ip() != ip {
            return None;
        }

        Some(bind_guard)
    }

    pub fn add(&mut self, port: u16, listener: Arc<TcpListener>) -> Result<(), ErrorCode> {
        let listeners = self.listeners.entry(port).or_default();
        if let Some(other) = listeners.first()
            && !other.shares_port_with(&listener)
        {
            return Err(ErrorCode::AlreadyExists);
        }

        listeners
            .try_reserve(1)
            .map_err(|_| ErrorCode::OutOfMemory)?;
        listeners.push(listener);
        Ok(())
    }

    pub fn remove(&mut self, port: u16, listener: &TcpListener) {
        let Some(listeners) = self.listeners.get_mut(&port) else {
            return;
        };

        listeners.retain(|other| !core::ptr::eq(Arc::as_ptr(other), listener));
        if listeners.is_empty() {
            self.listeners.remove(&port);
        }
    }

    /// Routes a packet from `remote` to a listener.
    pub fn route(&self, port: u16, remote: Endpoint) -> Option<Arc<TcpListener>> {
        let listeners = self.listeners.get(&port)?;

        // If there is a listener that has an unfinished handshake with the
        // remote, it must be picked again.
        for listener in listeners {
            if listener.has_handshake(remote) {
                return Some(listener.clone());
            }
        }

        // This is a new remote. Hash it to pick a listener.
        let hasher = self.listeners.hasher(); // Borrow a hasher from the map.
        let hash = hasher.hash_one(remote) as usize;
        let index = hash.checked_rem(listeners.len())?;
        listeners.get(index).cloned()
    }
}
