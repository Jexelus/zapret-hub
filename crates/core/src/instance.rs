use crate::prelude::*;

/// Result of trying to become the single running instance.
pub enum InstanceAcquire {
    /// This process owns the socket and may run.
    Primary(InstanceListener),
    /// Another instance is already running and was asked to show its window.
    Secondary,
}

/// A per-user Unix socket that enforces a single running instance.
pub struct InstanceListener {
    path: PathBuf,
    listener: UnixListener,
}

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

impl Drop for InstanceListener {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Sends a wake-up byte to the running instance.
pub fn notify_instance(path: &Path) -> bool {
    UnixStream::connect(path)
        .and_then(|mut stream| stream.write_all(b"show"))
        .is_ok()
}

/// Per-user runtime socket path.
pub fn instance_path() -> Option<PathBuf> {
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let user = std::env::var("USER")
        .or_else(|_| std::env::var("LOGNAME"))
        .unwrap_or_else(|_| "user".to_string());
    Some(dir.join(format!("zapret-hub-{user}.sock")))
}
