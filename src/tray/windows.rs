//! Windows notification-area icon and popup menu.
//!
//! The icon lives on a dedicated thread with a message-only window. Menu and
//! click actions are forwarded through the same `TrayAction` channel the Linux
//! tray uses, so the UI code does not care which backend is active.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_channel::{Receiver, Sender};

use windows_sys::Win32::Foundation::{
    ERROR_CLASS_ALREADY_EXISTS, GetLastError, HWND, LPARAM, POINT, WPARAM,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
    Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::HWND_MESSAGE;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CheckMenuRadioItem, CreateIconFromResourceEx, CreatePopupMenu, CreateWindowExW,
    DefWindowProcW, DestroyIcon, DestroyMenu, DestroyWindow, DispatchMessageW, GWLP_USERDATA,
    GetCursorPos, GetMessageW, GetWindowLongPtrW, HICON, HMENU, MF_GRAYED, MF_POPUP, MF_SEPARATOR,
    MF_STRING, MSG, PostMessageW, PostQuitMessage, RegisterClassW, SetForegroundWindow,
    SetWindowLongPtrW, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu,
    TranslateMessage, WM_APP, WM_CLOSE, WM_CONTEXTMENU, WM_DESTROY, WM_LBUTTONDBLCLK, WM_LBUTTONUP,
    WM_NULL, WM_RBUTTONUP, WNDCLASSW,
};

use zapret_hub_core::{
    TRAY_ICON_SIZE, TrayAction, TrayMenuItem, TrayMenuKind, TrayState, build_tray_menu,
    tray_action_for, tray_icon_ico,
};

const CLASS_NAME: &str = "ZapretHubTrayWindow";
const TRAY_UID: u32 = 1;
const WM_TRAY_CALLBACK: u32 = WM_APP + 1;
const WM_TRAY_UPDATE: u32 = WM_APP + 2;

struct TrayContext {
    state: Arc<Mutex<TrayState>>,
    actions: Sender<TrayAction>,
    icon: HICON,
}

/// Starts the tray thread. `available` becomes `true` after the icon is added.
pub fn spawn(
    state: Arc<Mutex<TrayState>>,
    actions: Sender<TrayAction>,
    updates: Receiver<()>,
    available: Arc<AtomicBool>,
) {
    let _ = std::thread::Builder::new()
        .name("zapret-hub-tray".to_string())
        .spawn(move || {
            let mut reported = false;
            loop {
                match run(&state, &actions, &updates, &available) {
                    Ok(()) => break,
                    Err(err) => {
                        if !reported {
                            eprintln!("zapret-hub: tray unavailable: {err}");
                            reported = true;
                        }
                    }
                }
                std::thread::sleep(Duration::from_secs(5));
            }
        });
}

fn run(
    state: &Arc<Mutex<TrayState>>,
    actions: &Sender<TrayAction>,
    updates: &Receiver<()>,
    available: &Arc<AtomicBool>,
) -> Result<(), String> {
    let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
    if instance.is_null() {
        return Err("GetModuleHandleW failed".to_string());
    }

    let class_name = wide(CLASS_NAME);
    let window_name = wide("zapret-hub");
    let class = WNDCLASSW {
        style: 0,
        lpfnWndProc: Some(wndproc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: instance,
        hIcon: std::ptr::null_mut(),
        hCursor: std::ptr::null_mut(),
        hbrBackground: std::ptr::null_mut(),
        lpszMenuName: std::ptr::null(),
        lpszClassName: class_name.as_ptr(),
    };
    let atom = unsafe { RegisterClassW(&class) };
    if atom == 0 {
        let error = unsafe { GetLastError() };
        if error != ERROR_CLASS_ALREADY_EXISTS {
            return Err(format!("RegisterClassW failed ({error})"));
        }
    }

    let hwnd = unsafe {
        CreateWindowExW(
            0,
            class_name.as_ptr(),
            window_name.as_ptr(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            std::ptr::null_mut(),
            instance,
            std::ptr::null(),
        )
    };
    if hwnd.is_null() {
        return Err("CreateWindowExW failed".to_string());
    }

    let icon = match create_icon() {
        Ok(icon) => icon,
        Err(err) => {
            unsafe {
                DestroyWindow(hwnd);
            }
            return Err(err);
        }
    };
    let context = Box::into_raw(Box::new(TrayContext {
        state: state.clone(),
        actions: actions.clone(),
        icon,
    }));
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, context as isize);
    }

    let mut data = nid_base(hwnd, unsafe { &*context });
    copy_tip(&mut data, &tooltip(state));
    if unsafe { Shell_NotifyIconW(NIM_ADD, &data) } == 0 {
        unsafe {
            // Clear the context first: WM_DESTROY must not post WM_QUIT, or
            // the retry in `spawn` would immediately exit its message loop.
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            let context = Box::from_raw(context);
            DestroyIcon(context.icon);
            DestroyWindow(hwnd);
        }
        return Err("Shell_NotifyIconW(NIM_ADD) failed".to_string());
    }

    let update_hwnd = hwnd as isize;
    let updates = updates.clone();
    std::thread::spawn(move || {
        while updates.recv_blocking().is_ok() {
            unsafe {
                PostMessageW(update_hwnd as HWND, WM_TRAY_UPDATE, 0, 0);
            }
        }
        unsafe {
            PostMessageW(update_hwnd as HWND, WM_CLOSE, 0, 0);
        }
    });

    available.store(true, Ordering::Relaxed);
    eprintln!("zapret-hub: tray ready");

    let mut message = unsafe { std::mem::zeroed::<MSG>() };
    while unsafe { GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) } > 0 {
        unsafe {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    Ok(())
}

fn create_icon() -> Result<HICON, String> {
    let ico = tray_icon_ico();
    let image = &ico[22..];
    let icon = unsafe {
        CreateIconFromResourceEx(
            image.as_ptr(),
            image.len() as u32,
            1,
            0x0003_0000,
            TRAY_ICON_SIZE as i32,
            TRAY_ICON_SIZE as i32,
            0,
        )
    };
    if icon.is_null() {
        Err("CreateIconFromResourceEx failed".to_string())
    } else {
        Ok(icon)
    }
}

fn nid_base(hwnd: HWND, context: &TrayContext) -> NOTIFYICONDATAW {
    let mut data = unsafe { std::mem::zeroed::<NOTIFYICONDATAW>() };
    data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = hwnd;
    data.uID = TRAY_UID;
    data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    data.uCallbackMessage = WM_TRAY_CALLBACK;
    data.hIcon = context.icon;
    data
}

fn copy_tip(data: &mut NOTIFYICONDATAW, text: &str) {
    let text = wide(text);
    let length = text.len().min(data.szTip.len());
    data.szTip[..length].copy_from_slice(&text[..length]);
    if length == data.szTip.len() {
        data.szTip[length - 1] = 0;
    }
}

fn tooltip(state: &Arc<Mutex<TrayState>>) -> String {
    let active = state
        .lock()
        .map(|state| state.service_active)
        .unwrap_or(false);
    if active {
        "zapret-hub — zapret2 active".to_string()
    } else {
        "zapret-hub — zapret2 inactive".to_string()
    }
}

unsafe extern "system" fn wndproc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> isize {
    match message {
        WM_TRAY_CALLBACK => {
            let context = unsafe { context(hwnd) };
            if !context.is_null() {
                let event = (lparam as u32) & 0xffff;
                match event {
                    WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
                        let _ = unsafe { &*context }.actions.send_blocking(TrayAction::Open);
                    }
                    WM_RBUTTONUP | WM_CONTEXTMENU => unsafe {
                        show_menu(hwnd, &*context);
                    },
                    _ => {}
                }
            }
            0
        }
        WM_TRAY_UPDATE => {
            let context = unsafe { context(hwnd) };
            if !context.is_null() {
                let context = unsafe { &*context };
                let mut data = nid_base(hwnd, context);
                copy_tip(&mut data, &tooltip(&context.state));
                unsafe {
                    Shell_NotifyIconW(NIM_MODIFY, &data);
                }
            }
            0
        }
        WM_DESTROY => {
            let context = unsafe { context(hwnd) };
            if !context.is_null() {
                let context = unsafe { Box::from_raw(context as *mut TrayContext) };
                let data = nid_base(hwnd, &context);
                unsafe {
                    Shell_NotifyIconW(NIM_DELETE, &data);
                    DestroyIcon(context.icon);
                    PostQuitMessage(0);
                }
            }
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

unsafe fn context(hwnd: HWND) -> *const TrayContext {
    unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const TrayContext }
}

unsafe fn show_menu(hwnd: HWND, context: &TrayContext) {
    let state = context
        .state
        .lock()
        .map(|state| state.clone())
        .unwrap_or_default();
    let model = build_tray_menu(&state);
    let menu = unsafe { build_menu(&model) };
    if menu.is_null() {
        return;
    }

    let mut point = POINT { x: 0, y: 0 };
    unsafe {
        GetCursorPos(&mut point);
        SetForegroundWindow(hwnd);
    }
    let command = unsafe {
        TrackPopupMenu(
            menu,
            TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
            point.x,
            point.y,
            0,
            hwnd,
            std::ptr::null(),
        )
    };
    let action = tray_action_for(&model, command as i32);
    unsafe {
        DestroyMenu(menu);
        PostMessageW(hwnd, WM_NULL, 0, 0);
    }
    if let Some(action) = action {
        let _ = context.actions.send_blocking(action);
    }
}

unsafe fn build_menu(root: &TrayMenuItem) -> HMENU {
    let menu = unsafe { CreatePopupMenu() };
    if !menu.is_null() {
        unsafe {
            append_items(menu, &root.children);
        }
    }
    menu
}

unsafe fn append_items(menu: HMENU, items: &[TrayMenuItem]) {
    let mut first_radio = 0u32;
    let mut last_radio = 0u32;
    let mut active_radio = None;

    for item in items {
        match item.kind {
            TrayMenuKind::Separator => unsafe {
                AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
            },
            TrayMenuKind::Submenu => {
                let submenu = unsafe { CreatePopupMenu() };
                if !submenu.is_null() {
                    unsafe {
                        append_items(submenu, &item.children);
                    }
                    let label = wide(&item.label);
                    unsafe {
                        AppendMenuW(menu, MF_POPUP, submenu as usize, label.as_ptr());
                    }
                }
            }
            TrayMenuKind::Radio { checked } => {
                let id = item.id as u32;
                if first_radio == 0 {
                    first_radio = id;
                }
                last_radio = id;
                if checked {
                    active_radio = Some(id);
                }
                let mut flags = MF_STRING;
                if !item.enabled {
                    flags |= MF_GRAYED;
                }
                let label = wide(&item.label);
                unsafe {
                    AppendMenuW(menu, flags, item.id as usize, label.as_ptr());
                }
            }
            TrayMenuKind::Standard => {
                let mut flags = MF_STRING;
                if !item.enabled {
                    flags |= MF_GRAYED;
                }
                let label = wide(&item.label);
                unsafe {
                    AppendMenuW(menu, flags, item.id as usize, label.as_ptr());
                }
            }
        }
    }

    if first_radio != 0
        && let Some(active) = active_radio
    {
        unsafe {
            CheckMenuRadioItem(menu, first_radio, last_radio, active, 0);
        }
    }
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}
