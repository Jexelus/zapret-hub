//! Unit tests, grouped by the module they cover.
//!
//! The shared command stubs and fixture builders live in [`common`]; every
//! other module is a thin `use super::*;` plus the tests for one core area.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use crate::*;

mod autostart;
mod checks;
mod command;
mod common;
mod engine;
mod engine_bundle;
mod hosts;
mod i18n;
mod install;
mod paths;
mod runtime;
mod sandbox;
mod settings;
mod status;
mod strategy;
mod telegram;
mod theme;
mod traffic;
mod watchdog;
