use core::any::Any;

use ftl_types::error::ErrorCode;
use ftl_types::handle::HandleRight;

use crate::shared_ref::SharedRef;

pub trait Handleable: Any + Send + Sync {
    /// Returns whether this object can be duplicated by `handle_duplicate`.
    fn is_duplicatable(&self) -> bool {
        true
    }
}

/// A reference to a kernel object and allowed operations on it.
pub struct Handle<T: Handleable + ?Sized> {
    object: SharedRef<T>,
    rights: HandleRight,
}

impl<T: Handleable + ?Sized> Handle<T> {
    pub fn new(object: SharedRef<T>, rights: HandleRight) -> Self {
        Self { object, rights }
    }

    pub fn object(&self) -> &SharedRef<T> {
        &self.object
    }

    pub fn rights(&self) -> HandleRight {
        self.rights
    }

    pub fn authorize(self, required: HandleRight) -> Result<SharedRef<T>, ErrorCode> {
        if self.rights.contains(required) {
            Ok(self.object)
        } else {
            Err(ErrorCode::NotAllowed)
        }
    }
}

impl<T: Handleable + ?Sized> Clone for Handle<T> {
    fn clone(&self) -> Self {
        Self {
            object: self.object.clone(),
            rights: self.rights,
        }
    }
}

/// A reference to any kernel object.
#[derive(Clone)]
pub struct AnyHandle(Handle<dyn Handleable>);

impl AnyHandle {
    /// Updates the rights of this handle.
    ///
    /// The new rights must be a subset of the current rights.
    pub fn update_rights(self, rights: HandleRight) -> Result<Self, ErrorCode> {
        if !self.0.rights.contains(rights) {
            // The new rights are not a subset.
            return Err(ErrorCode::NotAllowed);
        }

        Ok(AnyHandle(Handle {
            object: self.0.object,
            rights,
        }))
    }

    pub fn is_duplicatable(&self) -> bool {
        self.0.object.is_duplicatable()
    }

    pub fn is<T: Handleable>(&self) -> bool {
        <dyn Any>::is::<T>(&*self.0.object)
    }

    pub fn downcast<T: Handleable>(self) -> Option<Handle<T>> {
        let object = self.0.object.downcast().ok()?;
        let rights = self.0.rights;
        Some(Handle { object, rights })
    }
}

impl<T: Handleable> From<Handle<T>> for AnyHandle {
    fn from(handle: Handle<T>) -> Self {
        AnyHandle(Handle {
            object: handle.object,
            rights: handle.rights,
        })
    }
}
