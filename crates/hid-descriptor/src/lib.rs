//! Parsing primitives for USB HID report descriptors
//!
//! Parsing happens in two layers: [`ItemIter`] splits bytes into raw HID items,
//! then [`DescriptorBuilder`] applies the stateful HID rules to typed items.
//!
//! # Migrating maximum values
//!
//! [`GlobalState::logical_maximum`] and [`GlobalState::physical_maximum`] changed
//! from `Option<i32>` to `Option<i64>` to represent every value from `i32::MIN`
//! through `u32::MAX`. Update type annotations and widen existing `Option<i32>`
//! values with `.map(i64::from)`. Both minima remain `Option<i32>`.
//!
//! If a caller still needs `i32`, check for overflow when narrowing a maximum.
//!
//! ```
//! use hid_descriptor::GlobalState;
//!
//! let state = GlobalState {
//!     logical_maximum: Some(i64::from(u32::MAX)),
//!     ..GlobalState::default()
//! };
//! let legacy_maximum = state.logical_maximum.map(i32::try_from).transpose();
//! assert!(legacy_maximum.is_err());
//! ```

mod item;
mod parser;
mod semantic;
mod usage;

pub use item::{
    GlobalItem, GlobalTag, Item, ItemType, LocalItem, LocalTag, LongItem, MainDataFlags, MainItem,
    MainTag, RawItem, ShortItem,
};

pub use parser::{ItemIter, ParseError};
pub use semantic::{DescriptorBuilder, GlobalState, LocalState, SemanticError};
pub use usage::Usage;
