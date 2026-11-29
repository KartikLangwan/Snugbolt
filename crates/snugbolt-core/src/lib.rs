//! Snugbolt core. Pure Rust, no UI, no network, no Tauri.
//! Everything here is unit-testable on any OS and is reused by a future phone shell.

pub mod fit;
pub mod paths;
pub mod prompt;
pub mod search;
pub mod store;
pub mod tools;

/// Product constants. Single place to rename the app.
pub const APP_NAME: &str = "Snugbolt";
pub const APP_AUTHOR: &str = "Kartik Langwan";
pub const TAGLINE: &str = "Fast AI that stays home.";
