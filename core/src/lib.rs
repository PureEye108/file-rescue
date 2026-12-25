//! File Rescue core: read-only recovery engine.
//! Nothing in this crate ever writes to a scanned source.
pub mod util;
pub mod source;
pub mod model;
pub mod lznt1;
pub mod parts;
pub mod exfat;
pub mod ntfs;
pub mod fat;
pub mod carve;
pub mod scan;
pub mod recover;
pub mod recycle;
pub mod imaging;
pub mod platform;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
