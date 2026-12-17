use core::slice;

use ftl_utils::alignment::align_up;

use crate::Error;
use crate::dtb::Dtb;
use crate::endian::BE;
use crate::name::Name;
use crate::spec::FDT_PROP;

pub struct Prop<'a> {
    name: Name<'a>,
    value: &'a [u8],
}

impl<'a> Prop<'a> {
    pub fn name(&self) -> &[u8] {
        self.name.as_bytes()
    }

    pub fn as_u32_array(&self) -> Result<&'a [BE<u32>], Error> {
        if !self.value.len().is_multiple_of(size_of::<u32>()) {
            return Err(Error::ValueSizeNotAligned);
        }

        // SAFETY: The value is in the struct block, which is 4-byte aligned.
        let n = self.value.len() / size_of::<u32>();
        Ok(unsafe {
            let ptr = self.value.as_ptr() as *const BE<u32>;
            slice::from_raw_parts(ptr, n)
        })
    }

    pub fn as_u32(&self) -> Result<u32, Error> {
        let array = self.as_u32_array()?;
        let [value] = array else {
            return Err(Error::ValueSizeMismatch);
        };

        Ok(value.get())
    }

    /// Reads a value encoded in one or two cells, e.g. `linux,initrd-start`.
    pub fn as_u64(&self) -> Result<u64, Error> {
        let array = self.as_u32_array()?;
        match array {
            [value] => Ok(value.get() as u64),
            [high, low] => {
                let high = high.get() as u64;
                let low = low.get() as u64;
                Ok((high << 32) | low)
            }
            _ => Err(Error::ValueSizeMismatch),
        }
    }

    pub fn as_cstr(&self) -> Result<&'a [u8], Error> {
        for (i, b) in self.value.iter().enumerate() {
            if *b == 0 {
                return Ok(&self.value[..i]);
            }
        }

        Err(Error::NotNullTerminated)
    }

    pub fn as_bytes(&self) -> &'a [u8] {
        self.value
    }
}

pub struct PropIter<'a> {
    index: usize,
    dtb: Dtb<'a>,
}

impl<'a> PropIter<'a> {
    pub fn new(dtb: Dtb<'a>, index: usize) -> Self {
        Self { index, dtb }
    }

    /// Returns the property name at `nameoff` in the strings block.
    fn read_name(&self, nameoff: usize) -> Option<&'a [u8]> {
        let strings: &'a [u8] = self.dtb.strings;
        let name_rest = strings.get(nameoff..)?;
        let mut name_len = 0;
        for c in name_rest {
            if *c == 0 {
                break;
            }

            name_len += 1;
        }

        Some(&name_rest[..name_len])
    }
}

impl<'a> Iterator for PropIter<'a> {
    type Item = Prop<'a>;

    /// Returns the next property. Stops at the end of the properties, or a
    /// malformed property.
    fn next(&mut self) -> Option<Self::Item> {
        let structs: &'a [BE<u32>] = self.dtb.structs;
        if self.index + 2 >= structs.len() {
            return None;
        }

        let token = structs[self.index].get();
        if token != FDT_PROP {
            return None;
        }

        let len = structs[self.index + 1].get() as usize;
        let nameoff = structs[self.index + 2].get() as usize;
        let name = self.read_name(nameoff)?;

        let value_index = self.index + 3;
        let struct_rest_u32 = &structs[value_index..];
        let struct_rest_bytes = unsafe {
            let ptr = struct_rest_u32.as_ptr() as *const u8;
            slice::from_raw_parts(ptr, struct_rest_u32.len() * size_of::<u32>())
        };

        let raw_value = struct_rest_bytes.get(..len)?;

        let value_words = align_up(len, size_of::<u32>()) / size_of::<u32>();
        self.index = value_index + value_words;

        Some(Prop {
            name: Name::new(name),
            value: raw_value,
        })
    }
}
