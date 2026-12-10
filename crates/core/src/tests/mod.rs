//! Unit tests, grouped by the module they cover.
//!
//! The shared command stubs and fixture builders live in [`common`]; every
//! other module is a thin `use super::*;` plus the tests for one core area.

use std::cell::RefCell;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};

use crate::*;

mod checks;
mod command;
mod common;
mod engine;
mod hosts;
mod install;
mod runtime;
mod sandbox;
mod settings;
mod status;
mod strategy;
mod telegram;
mod theme;
mod traffic;
