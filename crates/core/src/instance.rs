//! Single-instance enforcement.
//!
//! Linux uses a per-user Unix socket in the runtime directory. Windows uses a
//! named mutex and a named auto-reset event: the mutex decides who is primary
//! and the event wakes the running instance when a second launch asks it to
//! show its window.

#[cfg(unix)]
use std::io::{Read, Write};
#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};
#[cfg(windows)]
use std::time::Duration;

#[cfg(unix)]
use crate::prelude::*;

/// Result of trying to become the single running instance.
pub enum InstanceAcquire {
    /// This process owns the socket and may run.
    Primary(InstanceListener),
    /// Another instance is already running and was asked to show its window.
    Secondary,
}

#[cfg(unix)]
pub struct InstanceListener {
    path: PathBuf,
    listener: UnixListener,
}

#[cfg(unix)]
impl InstanceListener {
    /// Binds the default runtime socket, or wakes the running instance.
    pub fn acquire_default() -> Result<InstanceAcquire, String> {
        let path = instance_path().ok_or_else(|| "no runtime directory".to_string())?;
        Self::acquire(&path)
    }

    /// Binds `path`. A live instance is notified and reported as
    /// [`InstanceAcquire::Secondary`]; a stale socket is replaced.
    pub fn acquire(path: &Path) -> Result<InstanceAcquire, String> {
        match UnixListener::bind(path) {
            Ok(listener) => Ok(InstanceAcquire::Primary(Self {
                path: path.to_path_buf(),
                listener,
            })),
            Err(err) if err.kind() == std::io::ErrorKind::AddrInUse => {
                if notify_instance(path) {
                    return Ok(InstanceAcquire::Secondary);
                }
                let _ = std::fs::remove_file(path);
                match UnixListener::bind(path) {
                    Ok(listener) => Ok(InstanceAcquire::Primary(Self {
                        path: path.to_path_buf(),
                        listener,
                    })),
                    Err(err) => Err(err.to_string()),
                }
            }
            Err(err) => Err(err.to_string()),
        }
    }

    /// Blocks until another process connects, then returns `true`.
    pub fn wait_for_show(&self) -> bool {
        let Ok((mut stream, _)) = self.listener.accept() else {
            return false;
        };
        let mut byte = [0u8; 1];
        let _ = stream.read(&mut byte);
        true
    }
}

#[cfg(unix)]
impl Drop for InstanceListener {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Sends a wake-up byte to the running instance.
#[cfg(unix)]
pub fn notify_instance(path: &Path) -> bool {
    UnixStream::connect(path)
        .and_then(|mut stream| stream.write_all(b"show"))
        .is_ok()
}

/// Per-user runtime socket path.
#[cfg(unix)]
pub fn instance_path() -> Option<PathBuf> {
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let user = std::env::var("USER")
        .or_else(|_| std::env::var("LOGNAME"))
        .unwrap_or_else(|_| "user".to_string());
    Some(dir.join(format!("zapret-hub-{user}.sock")))
}

#[cfg(windows)]
pub struct InstanceListener {
    mutex: windows_sys::Win32::Foundation::HANDLE,
    event: windows_sys::Win32::Foundation::HANDLE,
}

#[cfg(windows)]
const MUTEX_NAME: &str = "Local\\zapret-hub-single-instance";
#[cfg(windows)]
const EVENT_NAME: &str = "Local\\zapret-hub-show-window";

// The handles are kernel objects that may be used from the instance thread.
#[cfg(windows)]
unsafe impl Send for InstanceListener {}

#[cfg(windows)]
impl InstanceListener {
    /// Opens the default named mutex, or wakes the running instance.
    pub fn acquire_default() -> Result<InstanceAcquire, String> {
        Self::acquire_named(MUTEX_NAME, EVENT_NAME)
    }

    /// Binds an explicit pair of object names.
    ///
    /// Public to the crate so tests can use a name that cannot collide with a
    /// running application.
    pub(crate) fn acquire_named(
        mutex_name: &str,
        event_name: &str,
    ) -> Result<InstanceAcquire, String> {
        use windows_sys::Win32::Foundation::{
            CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, SetLastError,
        };
        use windows_sys::Win32::System::Threading::CreateMutexW;

        let mutex_name = wide(mutex_name);
        let owned_mutex = unsafe {
            SetLastError(0);
            CreateMutexW(std::ptr::null(), 0, mutex_name.as_ptr())
        };
        if owned_mutex.is_null() {
            return Err(std::io::Error::last_os_error().to_string());
        }

        let already_exists = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        if already_exists {
            unsafe {
                CloseHandle(owned_mutex);
            }
            notify_instance(event_name);
            return Ok(InstanceAcquire::Secondary);
        }

        let event = create_event(event_name);
        if event.is_null() {
            unsafe {
                CloseHandle(owned_mutex);
            }
            return Err(std::io::Error::last_os_error().to_string());
        }

        Ok(InstanceAcquire::Primary(Self {
            mutex: owned_mutex,
            event,
        }))
    }

    /// Blocks until another process signals the show event.
    pub fn wait_for_show(&self) -> bool {
        use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
        use windows_sys::Win32::System::Threading::{INFINITE, WaitForSingleObject};

        unsafe { WaitForSingleObject(self.event, INFINITE) == WAIT_OBJECT_0 }
    }
}

#[cfg(windows)]
impl Drop for InstanceListener {
    fn drop(&mut self) {
        use windows_sys::Win32::Foundation::CloseHandle;

        unsafe {
            CloseHandle(self.event);
            CloseHandle(self.mutex);
        }
    }
}

#[cfg(windows)]
fn create_event(name: &str) -> windows_sys::Win32::Foundation::HANDLE {
    use windows_sys::Win32::System::Threading::CreateEventW;

    let name = wide(name);
    unsafe { CreateEventW(std::ptr::null(), 0, 0, name.as_ptr()) }
}

/// Signals the running instance's auto-reset show event.
#[cfg(windows)]
fn notify_instance(event_name: &str) {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{EVENT_MODIFY_STATE, OpenEventW, SetEvent};

    let name = wide(event_name);
    for _ in 0..40 {
        let event = unsafe { OpenEventW(EVENT_MODIFY_STATE, 0, name.as_ptr()) };
        if !event.is_null() {
            unsafe {
                SetEvent(event);
                CloseHandle(event);
            }
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(windows)]
fn wide(name: &str) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;

    std::ffi::OsStr::new(name)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}
