//! Snugbolt core. Pure Rust, no UI, no network, no Tauri.
//! Everything here is unit-testable on any OS and is reused by a future phone shell.

pub mod compact;
pub mod confine;
pub mod agent;
pub mod fit;
pub mod paths;
pub mod permissions;
pub mod prompt;
pub mod recommend;
pub mod search;
pub mod selftest;
pub mod store;
pub mod tiers;
pub mod tools;
pub mod workspace;

/// Product constants. Single place to rename the app.
pub const APP_NAME: &str = "Snugbolt";
pub const APP_AUTHOR: &str = "Kartik Langwan";
pub const APP_AUTHOR_ABOUT: &str = "an independent developer from Delhi";
pub const APP_AUTHOR_URL: &str = "kartiklangwan.runs-on.dev";
pub const TAGLINE: &str = "Fast AI that stays home.";
