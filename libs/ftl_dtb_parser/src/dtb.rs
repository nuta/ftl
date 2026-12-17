use core::slice;

use crate::Error;
use crate::endian::BE;
use crate::node::NodeIter;
use crate::spec::*;

/// Reads the header and returns the total size of the blob.
///
/// # Safety
///
/// `dtb` must be 4-byte aligned, and readable for `size_of::<Header>()` bytes.
unsafe fn parse_header(dtb: *const u8) -> Result<usize, Error> {
    let header = unsafe { &*(dtb as *const Header) };
    if header.magic.get() != FDT_MAGIC {
        return Err(Error::InvalidMagic);
    }

    let total_size = header.totalsize.get() as usize;
    Ok(total_size)
}

/// Returns `offset..offset + size` if it's within `total_size`.
fn checked_range(offset: usize, size: usize, total_size: usize) -> Result<(usize, usize), Error> {
    let Some(end) = offset.checked_add(size) else {
        return Err(Error::ShorterThanTotalSize);
    };

    if end > total_size {
        return Err(Error::ShorterThanTotalSize);
    }

    Ok((offset, end))
}

#[derive(Clone, Copy)]
pub struct Dtb<'a> {
    len: usize,
    pub(crate) structs: &'a [BE<u32>],
    pub(crate) strings: &'a [u8],
}

impl<'a> Dtb<'a> {
    /// # Safety
    ///
    /// The caller must ensure `dtb` points to a valid device tree blob that is
    /// readable for the reported total size, and lives for `'a`.
    pub unsafe fn parse_from_ptr(dtb: *const u8) -> Result<Dtb<'a>, Error> {
        if dtb.align_offset(size_of::<u32>()) != 0 {
            return Err(Error::NotAligned);
        }

        let total_size = unsafe { parse_header(dtb)? };
        let slice = unsafe { slice::from_raw_parts(dtb, total_size) };
        Self::parse(slice)
    }

    pub fn parse(dtb: &'a [u8]) -> Result<Dtb<'a>, Error> {
        if dtb.len() < size_of::<Header>() {
            return Err(Error::TooShort);
        }

        if dtb.as_ptr().align_offset(size_of::<u32>()) != 0 {
            return Err(Error::NotAligned);
        }

        // SAFETY: The length and alignment are checked above.
        let total_size = unsafe { parse_header(dtb.as_ptr())? };
        if total_size > dtb.len() {
            return Err(Error::ShorterThanTotalSize);
        }

        // SAFETY: The length and alignment are checked above.
        let header = unsafe { &*(dtb.as_ptr() as *const Header) };

        let struct_off = header.off_dt_struct.get() as usize;
        let struct_size = header.size_dt_struct.get() as usize;
        let (struct_start, _) = checked_range(struct_off, struct_size, total_size)?;
        if !struct_start.is_multiple_of(size_of::<u32>()) {
            return Err(Error::NotAligned);
        }

        let struct_block = unsafe {
            let ptr = dtb.as_ptr().add(struct_start);
            let n = struct_size / size_of::<u32>();
            slice::from_raw_parts(ptr as *const BE<u32>, n)
        };

        let strings_off = header.off_dt_strings.get() as usize;
        let strings_size = header.size_dt_strings.get() as usize;
        let (strings_start, strings_end) = checked_range(strings_off, strings_size, total_size)?;
        let strings_block = &dtb[strings_start..strings_end];

        Ok(Self {
            len: total_size,
            structs: struct_block,
            strings: strings_block,
        })
    }

    /// Returns the dtb length in bytes.
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn nodes(&self) -> NodeIter<'a> {
        NodeIter::new(*self)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::LazyLock;

    use super::*;

    static SIMPLE_FDT: LazyLock<Vec<u8>> = LazyLock::new(|| {
        let mut fdt = vm_fdt::FdtWriter::new().unwrap();
        let root_node = fdt.begin_node("root").unwrap();
        fdt.property_string("compatible", "simple-device").unwrap();
        fdt.end_node(root_node).unwrap();
        fdt.finish().unwrap()
    });

    #[test]
    fn test_parse() {
        let parser = Dtb::parse(SIMPLE_FDT.as_slice()).unwrap();
        let mut nodes = parser.nodes();

        let node = nodes.next().unwrap().unwrap();
        assert_eq!(node.name(), b"root");

        let mut props = node.props();
        let prop = props.next().unwrap();
        assert_eq!(prop.name(), b"compatible");
        assert_eq!(prop.as_cstr().unwrap(), b"simple-device");

        assert!(nodes.next().is_none());
    }

    #[test]
    fn test_reg_and_nested_nodes() {
        let mut fdt = vm_fdt::FdtWriter::new().unwrap();
        let root = fdt.begin_node("").unwrap();
        fdt.property_u32("#address-cells", 2).unwrap();
        fdt.property_u32("#size-cells", 2).unwrap();
        let memory = fdt.begin_node("memory@40000000").unwrap();
        fdt.property_array_u64("reg", &[0x4000_0000, 0x800_0000])
            .unwrap();
        fdt.end_node(memory).unwrap();
        let chosen = fdt.begin_node("chosen").unwrap();
        fdt.property_string("bootargs", "hello").unwrap();
        fdt.end_node(chosen).unwrap();
        fdt.end_node(root).unwrap();
        let blob = fdt.finish().unwrap();

        let dtb = Dtb::parse(&blob).unwrap();
        let mut names = Vec::new();
        for node in dtb.nodes() {
            let node = node.unwrap();
            names.push(node.name().to_vec());
            if node.name() == b"memory@40000000" {
                let reg = node.reg(0).unwrap().unwrap();
                assert_eq!(reg.addr, 0x4000_0000);
                assert_eq!(reg.size, 0x800_0000);
            }
        }

        assert_eq!(
            names,
            vec![
                b"".to_vec(),
                b"memory@40000000".to_vec(),
                b"chosen".to_vec()
            ]
        );
    }

    #[test]
    fn test_invalid_magic() {
        let mut blob = SIMPLE_FDT.clone();
        blob[0] = 0;
        assert_eq!(Dtb::parse(&blob).err(), Some(Error::InvalidMagic));
    }
}
