use core::any::Any;
use core::ptr;

pub trait FileSystem: Any + Send + Sync {}

pub struct AnonFs {
    _private: (),
}

impl FileSystem for AnonFs {}

pub static ANON_FS: AnonFs = AnonFs { _private: () };

pub fn is_same_fs(a: &dyn FileSystem, b: &dyn FileSystem) -> bool {
    let a: &dyn Any = a;
    let b: &dyn Any = b;

    // Multiple file systems defined as zero-sized statics (e.g. DevFs) may
    // share the same address. Check the their types too.
    if a.type_id() != b.type_id() {
        return false;
    }

    ptr::addr_eq(a, b)
}
