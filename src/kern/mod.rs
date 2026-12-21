//! Gemeinsam für Windows und Linux.

// Der gemeinsame Ablauf wird Schritt für Schritt übernommen; Windows nutzt ihn noch nicht.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub mod ablauf;
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub mod ausschluss;
#[cfg_attr(not(windows), allow(dead_code))]
pub mod icon;
#[cfg_attr(not(windows), allow(dead_code))]
pub mod ota;
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub mod quelle;
#[cfg_attr(not(windows), allow(dead_code))]
pub mod text;
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub mod update;
pub mod version;
