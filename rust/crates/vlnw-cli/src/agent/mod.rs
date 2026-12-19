// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Agent loop, policy, dan eksekusi tool.
//!
//! Paritas dengan `src/agent/*`: urutan pipeline (parse → validasi → policy →
//! approval → eksekusi → batasi output) dan semua batas angka harus sama.

pub mod bytes;
pub mod compaction;
pub mod context;
pub mod coordinator;
pub mod effort;
#[path = "loop.rs"]
pub mod loop_;
pub mod policy;
pub mod retry;
pub mod schema;
pub mod session;
pub mod subagent;
pub mod tool_call;
pub mod tools;
pub mod types;
