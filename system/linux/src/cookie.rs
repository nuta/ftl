use ftl_types::handle::HandleId;

const KIND_SHIFT: u32 = usize::BITS - 12;
const KIND_MASK: usize = 0xf;
const PAYLOAD_MASK: usize = (1 << KIND_SHIFT) - 1;

const KIND_THREAD: usize = 0;
const KIND_NETWORK: usize = 1;
const KIND_CONSOLE: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cookie {
    Thread(HandleId),
    Network,
    Console,
}

impl Cookie {
    pub fn from_usize(raw: usize) -> Option<Self> {
        let kind = (raw >> KIND_SHIFT) & KIND_MASK;
        let payload = raw & PAYLOAD_MASK;
        match kind {
            KIND_THREAD => Some(Cookie::Thread(HandleId::new(payload))),
            KIND_NETWORK => Some(Cookie::Network),
            KIND_CONSOLE => Some(Cookie::Console),
            _ => None,
        }
    }

    pub fn as_usize(self) -> usize {
        let (kind, payload) = match self {
            Cookie::Thread(id) => (KIND_THREAD, id.as_usize()),
            Cookie::Network => (KIND_NETWORK, 0),
            Cookie::Console => (KIND_CONSOLE, 0),
        };

        (kind << KIND_SHIFT) | payload
    }
}
