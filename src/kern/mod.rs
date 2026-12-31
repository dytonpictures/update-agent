//! Gemeinsam für Windows und Linux.

// Der gemeinsame Ablauf wird Schritt für Schritt übernommen; Windows nutzt ihn noch nicht.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub mod ablauf;
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub mod ausschluss;
#[cfg_attr(not(windows), allow(dead_code))]
pub mod icon;
pub mod kanal;
pub mod konfig;
#[cfg_attr(not(windows), allow(dead_code))]
pub mod ota;
// Entscheidungen für den Rückweg nach einem Update; die Systeme binden sie mit Ticket 17 an.
pub mod ansicht;
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub mod quelle;
#[allow(dead_code)]
pub mod rollback;
pub mod suche;
#[cfg_attr(not(windows), allow(dead_code))]
pub mod text;
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub mod update;
pub mod verlauf;
pub mod version;
