//! System tray integration.
//!
//! Linux uses the StatusNotifierItem and DBusMenu protocols. Windows uses a
//! native `Shell_NotifyIconW` icon with a Win32 popup menu.

#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub use unix::spawn;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::spawn;
