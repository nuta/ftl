use core::mem;
use core::slice;

use crate::ArrayVec;

/// A map with an array-backed fixed-size capacity.
///
/// This is good for very small maps (N < 8).
pub struct ArrayMap<K, V, const N: usize> {
    entries: ArrayVec<(K, V), N>,
}

impl<K, V, const N: usize> Default for ArrayMap<K, V, N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K, V, const N: usize> ArrayMap<K, V, N> {
    pub const fn new() -> Self {
        Self {
            entries: ArrayVec::new(),
        }
    }

    pub const fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub const fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn iter(&self) -> slice::Iter<'_, (K, V)> {
        self.entries.iter()
    }
}

impl<K: Eq, V, const N: usize> ArrayMap<K, V, N> {
    fn lookup(&self, key: &K) -> Option<usize> {
        for (index, (entry_key, _)) in self.entries.iter().enumerate() {
            if entry_key == key {
                return Some(index);
            }
        }

        None
    }

    pub fn contains_key(&self, key: &K) -> bool {
        self.lookup(key).is_some()
    }

    pub fn get(&self, key: &K) -> Option<&V> {
        let index = self.lookup(key)?;
        let (_, value) = &self.entries.as_slice()[index];
        Some(value)
    }

    pub fn get_mut(&mut self, key: &K) -> Option<&mut V> {
        let index = self.lookup(key)?;
        let (_, value) = &mut self.entries.as_slice_mut()[index];
        Some(value)
    }

    pub fn try_insert(&mut self, key: K, value: V) -> Result<Option<V>, (K, V)> {
        if let Some(index) = self.lookup(&key) {
            // Replace the existing value.
            let (_, old) = &mut self.entries.as_slice_mut()[index];
            let old = mem::replace(old, value);
            return Ok(Some(old));
        }

        self.entries.try_push((key, value))?;
        Ok(None)
    }

    pub fn remove(&mut self, key: &K) -> Option<V> {
        let index = self.lookup(key)?;

        // Move the entry to be removed to the end of the array.
        let last = self.entries.len() - 1;
        self.entries.as_slice_mut().swap(index, last);

        // Pop the last entry.
        let (_, value) = self.entries.pop()?;
        Some(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_insert_and_get() {
        let mut map = ArrayMap::<u8, char, 2>::new();
        assert!(map.is_empty());
        assert_eq!(map.get(&1), None);

        assert_eq!(map.try_insert(1, 'A'), Ok(None));
        assert_eq!(map.try_insert(2, 'B'), Ok(None));
        assert_eq!(map.len(), 2);

        assert_eq!(map.get(&1), Some(&'A'));
        assert_eq!(map.get(&2), Some(&'B'));
        assert!(map.contains_key(&1));
        assert!(!map.contains_key(&3));
    }

    #[test]
    fn test_replace() {
        let mut map = ArrayMap::<u8, char, 1>::new();
        assert_eq!(map.try_insert(1, 'A'), Ok(None));
        assert_eq!(map.try_insert(1, 'B'), Ok(Some('A')));
        assert_eq!(map.len(), 1);
        assert_eq!(map.get(&1), Some(&'B'));
    }

    #[test]
    fn test_full() {
        let mut map = ArrayMap::<u8, char, 1>::new();
        assert_eq!(map.try_insert(1, 'A'), Ok(None));
        assert_eq!(map.try_insert(2, 'B'), Err((2, 'B')));
        assert_eq!(map.len(), 1);
    }

    #[test]
    fn test_get_mut() {
        let mut map = ArrayMap::<u8, char, 1>::new();
        map.try_insert(1, 'A').unwrap();
        *map.get_mut(&1).unwrap() = 'B';
        assert_eq!(map.get(&1), Some(&'B'));
    }

    #[test]
    fn test_remove() {
        let mut map = ArrayMap::<u8, char, 3>::new();
        map.try_insert(1, 'A').unwrap();
        map.try_insert(2, 'B').unwrap();

        assert_eq!(map.remove(&1), Some('A'));
        assert_eq!(map.remove(&1), None);
        assert_eq!(map.len(), 1);
        assert_eq!(map.get(&2), Some(&'B'));

        assert_eq!(map.try_insert(4, 'D'), Ok(None));
        assert_eq!(map.len(), 2);
        assert_eq!(map.get(&4), Some(&'D'));
    }
}
