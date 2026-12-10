//! Standard-library imports shared by the core modules.

pub(crate) use std::collections::VecDeque;
pub(crate) use std::io::{Read, Write};
pub(crate) use std::os::unix::fs::PermissionsExt;
pub(crate) use std::os::unix::net::{UnixListener, UnixStream};
pub(crate) use std::path::{Path, PathBuf};
pub(crate) use std::process::Command;
pub(crate) use std::time::Duration;
