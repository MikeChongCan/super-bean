//! Mirror the API schema so the native API has no Web serialization dependency.
use serde::{Deserialize, Serialize};
use superbean_api as api;

pub trait Convert: Sized {
    fn converted<T>(self) -> T
    where
        Self: Map<T>,
    {
        self.map_to()
    }
}
impl<T> Convert for T {}
pub trait Map<T> {
    fn map_to(self) -> T;
}
macro_rules! identity {
    ($($t:ty),*) => {$(
        impl Map<$t> for $t {
            fn map_to(self) -> Self { self }
        }
    )*}
}
identity!(String, i64, u64, i32, u8, bool, HashMap<i32, u64>);
impl<A: Map<B>, B> Map<Option<B>> for Option<A> {
    fn map_to(self) -> Option<B> {
        self.map(Map::map_to)
    }
}
impl<A: Map<B>, B> Map<Vec<B>> for Vec<A> {
    fn map_to(self) -> Vec<B> {
        self.into_iter().map(Map::map_to).collect()
    }
}
impl<A: Map<B>, B> Map<HashMap<String, B>> for HashMap<String, A> {
    fn map_to(self) -> HashMap<String, B> {
        self.into_iter().map(|(k, v)| (k, v.map_to())).collect()
    }
}
macro_rules! records {
    ($(
        $(#[$doc:meta])* pub struct $name:ident { $(pub $field:ident: $ty:ty,)* }
    )*) => {$(
        #[derive(Serialize, Deserialize)]
        pub struct $name { $(pub $field: $ty,)* }

        impl Map<$name> for api::$name {
            fn map_to(self) -> $name {
                $name { $($field: self.$field.map_to(),)* }
            }
        }
        impl Map<api::$name> for $name {
            fn map_to(self) -> api::$name {
                api::$name { $($field: self.$field.map_to(),)* }
            }
        }
    )*}
}

// Fieldless enums are strings. Other enums are TypeScript discriminated unions.
macro_rules! declare_enum {
    ($name:ident { $($variant:ident,)* }) => {
        #[derive(Serialize, Deserialize)]
        pub enum $name { $($variant,)* }
    };
    ($name:ident $body:tt) => {
        #[derive(Serialize, Deserialize)]
        #[serde(tag = "type")]
        pub enum $name $body
    }
}
macro_rules! enums {
    ($(
        $(#[$doc:meta])* pub enum $name:ident {
            $( $(#[$comment:meta])* $variant:ident $({ $($field:ident: $ty:ty),* $(,)? })?,)*
        }
    )*) => {$(
        declare_enum!($name { $($variant $({ $($field: $ty,)* })?,)* });
        impl Map<$name> for api::$name {
            fn map_to(self) -> $name {
                match self {
                    $(Self::$variant $({ $($field,)* })? =>
                        $name::$variant $({ $($field: $field.map_to(),)* })?,)*
                }
            }
        }
        impl Map<api::$name> for $name {
            fn map_to(self) -> api::$name {
                match self {
                    $(Self::$variant $({ $($field,)* })? =>
                        api::$name::$variant $({ $($field: $field.map_to(),)* })?,)*
                }
            }
        }
    )*}
}
include!("../../api/src/schema.rs");
