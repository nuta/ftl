use crate::device::Device;
use crate::env::Env;

pub const MAX_SEGMENTS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Read,
    Write,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Full,
    InvalidRequest,
    Io,
    Bug,
}

#[derive(Debug, Clone, Copy)]
pub struct Segment {
    pub paddr: usize,
    pub len: usize,
}

#[derive(Debug)]
pub struct Request<'a> {
    pub op: Op,
    pub block: u64,
    pub segments: &'a [Segment],
}

pub trait Driver: Send + Sync {
    type Token: Send;

    fn probe(env: &dyn Env, device: &Device) -> Option<Self>
    where
        Self: Sized;

    fn block_size(&self) -> usize;
    fn num_blocks(&self) -> u64;
    fn max_inflights(&self) -> usize;
    // Tries to submit a request to the device. Returns `Error::Full` if the
    // queue is full.
    fn try_submit(
        &self,
        env: &dyn Env,
        token: Self::Token,
        request: &Request<'_>,
    ) -> Result<(), (Self::Token, Error)>;
    fn handle_interrupt(&self, env: &dyn Env);
    fn poll(&self, env: &dyn Env) -> Option<(Self::Token, Result<(), Error>)>;
}
