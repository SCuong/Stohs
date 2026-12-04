//! Core domain logic, configuration, persistence, naming, imaging, and i18n for Stohs.

pub mod cli;
pub mod config;
pub mod error;
pub mod history;
pub mod i18n;
pub mod image_effects;
pub mod image_io;
pub mod logging;
pub mod name_parser;
mod named_colors;
pub mod paths;
#[cfg(feature = "sqlite")]
pub mod profile_import;

pub use error::{CoreError, CoreResult};
pub mod scrolling;
