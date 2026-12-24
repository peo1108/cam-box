//! View tree, extracted from `main.rs` into per-domain `impl App` blocks.

mod abl_analysis;
mod about;
mod advanced;
mod apps;
mod chrome;
pub(crate) mod components;
mod dashboard;
mod firmware_backup;
mod flash;
mod konabess;
mod mirror;
mod parts;
mod popups;
mod reboot;
mod root;
mod settings;
mod setup;
#[cfg(test)]
pub(crate) use chrome::sidebar_height;
pub(crate) use setup::setup_outcome_text;
pub(crate) mod styles;
mod sysupdate;
mod terminal;
mod unroot;
