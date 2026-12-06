use crate::device::Device;
use crate::env::Env;

pub const SECTOR_SIZE: usize = 512;
pub const MAX_SEGMENTS: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Read,
    Write,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    QueueFull,
    InvalidRequest,
    Io,
}

#[derive(Debug, Clone, Copy)]
pub struct Segment {
    pub paddr: usize,
    pub len: usize,
}

#[derive(Debug)]
pub struct Request<'a> {
    pub op: Op,
    pub sector: u64,
    pub segments: &'a [Segment],
}

pub trait Driver: Send + Sync {
    fn probe(env: &dyn Env, device: &Device) -> Option<Self>
    where
        Self: Sized;

    fn num_sectors(&self) -> u64;
    fn max_inflight(&self) -> usize;
    fn try_submit(&self, env: &dyn Env, request: &Request<'_>) -> Result<usize, Error>;
    fn handle_interrupt(&self, env: &dyn Env);
    fn pop_completed(&self, env: &dyn Env) -> Option<(usize, Result<(), Error>)>;
}
