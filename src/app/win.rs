//! Windows window show/hide helpers and child-process lifetime management.

use std::process::Child;

use gpui_kit::*;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, HWND};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    SW_HIDE, SW_SHOW, SetForegroundWindow, ShowWindow,
};

fn hwnd(window: &Window) -> Option<HWND> {
    let handle = HasWindowHandle::window_handle(window).ok()?;
    match handle.as_raw() {
        RawWindowHandle::Win32(win32) => Some(win32.hwnd.get() as HWND),
        _ => None,
    }
}

/// Hides the window without destroying it, so the tray can bring it back.
pub(crate) fn hide_window(window: &Window) {
    if let Some(hwnd) = hwnd(window) {
        unsafe {
            ShowWindow(hwnd, SW_HIDE);
        }
    }
}

/// Restores and focuses a window hidden by [`hide_window`].
pub(crate) fn show_window(window: &Window) {
    if let Some(hwnd) = hwnd(window) {
        unsafe {
            ShowWindow(hwnd, SW_SHOW);
            SetForegroundWindow(hwnd);
        }
    }
}

/// Job object that terminates every assigned process when the app exits.
///
/// The kernel closes the handle on normal exit, crash or a forced termination,
/// so a child proxy can never outlive the app.
pub(crate) struct ChildJob(HANDLE);

impl Drop for ChildJob {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

/// Creates a job object that kills its processes when the last handle closes.
pub(crate) fn create_child_job() -> Option<ChildJob> {
    unsafe {
        let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if handle.is_null() {
            return None;
        }
        let job = ChildJob(handle);
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let ok = SetInformationJobObject(
            job.0,
            JobObjectExtendedLimitInformation,
            &info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION as *const _,
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        if ok == 0 {
            return None;
        }
        Some(job)
    }
}

/// Assigns a spawned proxy process to `job`.
///
/// Assignment can be denied when the app itself already runs inside a
/// restrictive job; the proxy is still killed by the explicit stop path, so a
/// failure here is not fatal.
pub(crate) fn assign_child_to_job(job: &ChildJob, child: &Child) {
    use std::os::windows::io::AsRawHandle;

    unsafe {
        AssignProcessToJobObject(job.0, child.as_raw_handle() as HANDLE);
    }
}
