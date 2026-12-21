//! Gemeinsam für Windows und Linux.

#[cfg_attr(not(windows), allow(dead_code))]
pub mod icon;
#[cfg_attr(not(windows), allow(dead_code))]
pub mod ota;
#[cfg_attr(not(windows), allow(dead_code))]
pub mod text;
pub mod version;
