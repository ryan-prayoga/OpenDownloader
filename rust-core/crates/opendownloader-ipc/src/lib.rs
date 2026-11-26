//! Protokol IPC OpenDownloader: framing biner, pesan JSON, dan klien sinkron.
//!
//! Dipakai dua sisi: native host Chrome (klien, proses kecil) dan server di aplikasi (core).

pub mod framing;
pub mod message;
pub mod client;
