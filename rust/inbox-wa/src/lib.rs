//! Camada WhatsApp em Rust (porte de `server/whatsapp.ts` sobre o crate `whatsapp-rust`).
//! A sessão fica em `DATA_DIR/wa-rust/` (formato diferente da pasta do Baileys: trocar exige parear de novo).

mod calls;
mod camera;
mod client;
mod fields;
pub mod events;
pub mod outgoing;
pub mod contacts;
pub mod errors;
pub mod history;
pub mod ingest;
pub mod jid;
pub mod poll;
pub mod presence;
pub mod text;
mod video;
mod video_rate;
pub use client::WhatsApp;
