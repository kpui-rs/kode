// @author kongweiguang
#![deny(unsafe_code)]

//! Crate-internal macros to eliminate repetitive getter and newtype ID boilerplate.

macro_rules! impl_getters {
    ($ty:ty { $( $rest:tt )* }) => {
        impl $ty {
            crate::macros::impl_getters!(@methods $( $rest )*);
        }
    };
    (@methods) => {};
    (@methods $(#[$meta:meta])* const copy $name:ident -> $ret:ty => $field:ident; $( $rest:tt )*) => {
        $(#[$meta])* #[must_use] pub const fn $name(&self) -> $ret { self.$field }
        crate::macros::impl_getters!(@methods $( $rest )*);
    };
    (@methods $(#[$meta:meta])* const val $name:ident -> $ret:ty => $field:ident; $( $rest:tt )*) => {
        $(#[$meta])* #[must_use] pub const fn $name(self) -> $ret { self.$field }
        crate::macros::impl_getters!(@methods $( $rest )*);
    };
    (@methods $(#[$meta:meta])* const ref $name:ident -> $ret:ty => $field:ident; $( $rest:tt )*) => {
        $(#[$meta])* #[must_use] pub const fn $name(&self) -> &$ret { &self.$field }
        crate::macros::impl_getters!(@methods $( $rest )*);
    };
    (@methods $(#[$meta:meta])* deref $name:ident -> $ret:ty => $field:ident; $( $rest:tt )*) => {
        $(#[$meta])* #[must_use] pub fn $name(&self) -> $ret { &self.$field }
        crate::macros::impl_getters!(@methods $( $rest )*);
    };
    (@methods $(#[$meta:meta])* opt_deref $name:ident -> $ret:ty => $field:ident; $( $rest:tt )*) => {
        $(#[$meta])* #[must_use] pub fn $name(&self) -> Option<$ret> { self.$field.as_deref() }
        crate::macros::impl_getters!(@methods $( $rest )*);
    };
}

macro_rules! impl_u64_id {
    ($ty:ty, $new_doc:literal, $raw_doc:literal, $def_doc:literal) => {
        impl $ty {
            #[doc = $new_doc]
            #[must_use]
            pub const fn new(raw: u64) -> Self { Self(raw) }

            #[doc = $raw_doc]
            #[must_use]
            pub const fn raw(self) -> u64 { self.0 }

            #[doc = $def_doc]
            #[must_use]
            pub const fn is_defined(self) -> bool { self.0 != 0 }
        }
    };
}

pub(crate) use impl_getters;
pub(crate) use impl_u64_id;
