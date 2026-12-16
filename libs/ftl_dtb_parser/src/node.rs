use core::slice;

use ftl_arrayvec::ArrayVec;
use ftl_utils::alignment::align_up;

use crate::Error;
use crate::dtb::Dtb;
use crate::endian::BE;
use crate::name::Name;
use crate::prop::Prop;
use crate::prop::PropIter;
use crate::spec::FDT_BEGIN_NODE;
use crate::spec::FDT_END;
use crate::spec::FDT_END_NODE;
use crate::spec::FDT_NOP;
use crate::spec::FDT_PROP;

/// The maximum depth of nodes.
const DEPTH_MAX: usize = 8;

fn find_parent_bus(ancestors: &[Parent]) -> Result<(u32, u32), Error> {
    for parent in ancestors.iter().rev() {
        if let Parent::Bus {
            address_cells,
            size_cells,
            ..
        } = parent
        {
            return Ok((*address_cells, *size_cells));
        }
    }

    Err(Error::MissingParent)
}

/// Reads a big-endian integer consisting of `cells.len()` cells.
fn read_cells(cells: &[BE<u32>]) -> u64 {
    let mut value = 0u64;
    for cell in cells {
        value = (value << 32) | cell.get() as u64;
    }

    value
}

pub struct Reg {
    pub addr: u64,
    pub size: u64,
}

pub struct Node<'a> {
    dtb: Dtb<'a>,
    /// The ancestors and this node itself (the last one).
    parents: ArrayVec<Parent, DEPTH_MAX>,
    name: Name<'a>,
    props_index: usize,
}

impl<'a> Node<'a> {
    pub(crate) fn new(
        dtb: Dtb<'a>,
        parents: ArrayVec<Parent, DEPTH_MAX>,
        name: Name<'a>,
        props_index: usize,
    ) -> Self {
        Self {
            dtb,
            parents,
            name,
            props_index,
        }
    }

    pub fn name(&self) -> &'a [u8] {
        self.name.as_bytes()
    }

    pub fn props(&self) -> PropIter<'a> {
        PropIter::new(self.dtb, self.props_index)
    }

    /// Finds a property by its name.
    pub fn find_prop(&self, name: &[u8]) -> Option<Prop<'a>> {
        for prop in self.props() {
            if prop.name() == name {
                return Some(prop);
            }
        }

        None
    }

    /// Returns the ancestors of this node, excluding this node itself.
    fn ancestors(&self) -> &[Parent] {
        let parents = self.parents.as_slice();
        let Some((_this, ancestors)) = parents.split_last() else {
            return &[];
        };

        ancestors
    }

    /// Returns `true` if the node is a reserved memory node.
    pub fn is_reserved_memory_node(&self) -> bool {
        for parent in self.ancestors() {
            if let Parent::Bus {
                is_reserved_memory: true,
                ..
            } = parent
            {
                return true;
            }
        }

        false
    }

    /// Parses the `index`-th `(address, size)` pair in the `reg` property.
    ///
    /// <https://devicetree-specification.readthedocs.io/en/stable/devicetree-basics.html#reg>
    pub fn reg(&self, index: usize) -> Result<Option<Reg>, Error> {
        let Some(reg_prop) = self.find_prop(b"reg") else {
            return Ok(None);
        };

        let (address_cells, size_cells) = find_parent_bus(self.ancestors())?;
        let address_cells = address_cells as usize;
        let size_cells = size_cells as usize;
        let u32_array = reg_prop.as_u32_array()?;

        let entry_len = address_cells + size_cells;
        if entry_len == 0 || !u32_array.len().is_multiple_of(entry_len) {
            return Err(Error::ValueSizeMismatch);
        }

        let start = index * entry_len;
        let Some(entry) = u32_array.get(start..start + entry_len) else {
            return Ok(None);
        };

        let addr = read_cells(&entry[..address_cells]);
        let size = read_cells(&entry[address_cells..]);
        Ok(Some(Reg { addr, size }))
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Parent {
    Bus {
        address_cells: u32,
        size_cells: u32,
        is_reserved_memory: bool,
    },
    None,
}

pub struct NodeIter<'a> {
    parents: ArrayVec<Parent, DEPTH_MAX>,
    index: usize,
    dtb: Dtb<'a>,
}

impl<'a> NodeIter<'a> {
    pub fn new(dtb: Dtb<'a>) -> Self {
        Self {
            parents: ArrayVec::new(),
            index: 0,
            dtb,
        }
    }

    /// Parses the node beginning at `self.index` (right after the
    /// FDT_BEGIN_NODE token).
    fn parse_node(&mut self) -> Result<Node<'a>, Error> {
        let structs: &'a [BE<u32>] = self.dtb.structs;

        // Parse the node name.
        let name_index = self.index;
        let mut name_len = 0;
        'outer: loop {
            if self.index >= structs.len() {
                return Err(Error::NodeNameOutOfBounds);
            }

            let chars = structs[self.index].get();
            for c in chars.to_be_bytes() {
                if c == 0 {
                    break 'outer;
                }

                name_len += 1;
            }

            self.index += 1;
        }

        // Advance the index to the values.
        let aligned_bytes = align_up(name_len + 1, size_of::<u32>());
        let name_words = aligned_bytes / size_of::<u32>();
        self.index = name_index + name_words;

        // Extract the slice of the node name.
        let name_bytes = unsafe {
            let ptr = structs[name_index..].as_ptr() as *const u8;
            slice::from_raw_parts(ptr, name_len)
        };

        // Parse the #address-cells and #size-cells properties if they exist.
        let mut address_cells = None;
        let mut size_cells = None;
        for prop in PropIter::new(self.dtb, self.index) {
            match prop.name() {
                b"#address-cells" => {
                    address_cells = Some(prop.as_u32()?);
                }
                b"#size-cells" => {
                    size_cells = Some(prop.as_u32()?);
                }
                _ => {}
            }
        }

        let parent = match (address_cells, size_cells) {
            (Some(address_cells), Some(size_cells)) => {
                Parent::Bus {
                    is_reserved_memory: name_bytes == b"reserved-memory",
                    address_cells,
                    size_cells,
                }
            }
            _ => Parent::None,
        };

        if self.parents.try_push(parent).is_err() {
            return Err(Error::TooDeep);
        }

        Ok(Node::new(
            self.dtb,
            self.parents.clone(),
            Name::new(name_bytes),
            self.index,
        ))
    }
}

impl<'a> Iterator for NodeIter<'a> {
    type Item = Result<Node<'a>, Error>;

    fn next(&mut self) -> Option<Self::Item> {
        // Here's the tree structure described in the specification:
        //
        // > - (optionally) any number of FDT_NOP tokens
        // > - FDT_BEGIN_NODE token
        // >   - The node’s name as a null-terminated string
        // >   - [zeroed padding bytes to align to a 4-byte boundary]
        // >
        // > - For each property of the node:
        // >   - (optionally) any number of FDT_NOP tokens
        // >   - FDT_PROP token
        // >     - property information as given in section 5.4.1
        // >     - [zeroed padding bytes to align to a 4-byte boundary]
        // >
        // > - Representations of all child nodes in this format
        // > - (optionally) any number of FDT_NOP tokens
        // > - FDT_END_NODE token
        // >
        // > <https://devicetree-specification.readthedocs.io/en/stable/flattened-format.html#tree-structure>
        let structs: &'a [BE<u32>] = self.dtb.structs;
        while self.index < structs.len() {
            let token = structs[self.index].get();
            match token {
                // Begin a new node.
                FDT_BEGIN_NODE => {
                    // Skip the token (FDT_BEGIN_NODE).
                    self.index += 1;
                    let result = self.parse_node();
                    if result.is_err() {
                        // Stop the iteration.
                        self.index = structs.len();
                    }

                    return Some(result);
                }
                // End the current node.
                FDT_END_NODE => {
                    self.index += 1;
                    self.parents.pop();
                }
                // A node property.
                FDT_PROP => {
                    if self.index + 2 >= structs.len() {
                        self.index = structs.len();
                        return Some(Err(Error::PropOutOfBounds));
                    }

                    let len = structs[self.index + 1].get() as usize;
                    let value_words = align_up(len, size_of::<u32>()) / size_of::<u32>();
                    self.index += 3 + value_words;
                }
                FDT_NOP => {
                    self.index += 1;
                }
                FDT_END => {
                    return None;
                }
                _ => {
                    self.index = structs.len();
                    return Some(Err(Error::UnknownToken(token)));
                }
            }
        }

        None
    }
}
