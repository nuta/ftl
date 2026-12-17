/// A big-endian field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct BE<T> {
    value: T,
}

impl BE<u32> {
    pub fn get(&self) -> u32 {
        u32::from_be(self.value)
    }
}
