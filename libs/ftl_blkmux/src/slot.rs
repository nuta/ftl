use alloc::vec::Vec;

use ftl_types::error::ErrorCode;

#[derive(Debug)]
pub struct Slot(usize);

pub(crate) struct SlotTable<T> {
    entries: Vec<Option<T>>,
    len: usize,
}

impl<T> SlotTable<T> {
    pub(crate) fn new(capacity: usize) -> Result<Self, ErrorCode> {
        let mut entries = Vec::new();
        if entries.try_reserve_exact(capacity).is_err() {
            return Err(ErrorCode::OutOfMemory);
        }

        entries.resize_with(capacity, || None);
        Ok(Self { entries, len: 0 })
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub(crate) fn insert(&mut self, value: T) -> Result<(Slot, &T), T> {
        let mut free = None;
        for (index, entry) in self.entries.iter().enumerate() {
            if entry.is_none() {
                free = Some(index);
                break;
            }
        }

        let Some(index) = free else {
            return Err(value);
        };

        self.len += 1;
        let entry = self.entries[index].insert(value);
        Ok((Slot(index), entry))
    }

    pub(crate) fn remove(&mut self, slot: Slot) -> Option<T> {
        let Some(entry) = self.entries.get_mut(slot.0) else {
            return None;
        };

        let Some(value) = entry.take() else {
            return None;
        };

        self.len -= 1;
        Some(value)
    }
}
