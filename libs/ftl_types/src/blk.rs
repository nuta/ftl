#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct Completion {
    pub cookie: usize,
    pub result: isize,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct Info {
    /// The number of blocks in the disk.
    pub num_blocks: u64,
    /// The size of a block in bytes.
    pub block_size: usize,
}
