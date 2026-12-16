//! A Flattened Device Tree (FDT, aka DTB) parser.
#![cfg_attr(not(test), no_std)]

mod dtb;
mod endian;
mod name;
mod node;
mod prop;
mod spec;

pub use dtb::Dtb;
pub use endian::BE;
pub use name::Name;
pub use node::Node;
pub use node::NodeIter;
pub use node::Reg;
pub use prop::Prop;
pub use prop::PropIter;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    TooShort,
    InvalidMagic,
    ShorterThanTotalSize,
    NotAligned,
    UnknownToken(u32),
    NodeNameOutOfBounds,
    PropOutOfBounds,
    ValueSizeNotAligned,
    ValueSizeMismatch,
    MissingParent,
    NotNullTerminated,
    TooDeep,
}
