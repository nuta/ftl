#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct Completion {
    pub cookie: usize,
    pub result: isize,
}
