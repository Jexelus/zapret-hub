//! System tray integration through the StatusNotifierItem and DBusMenu
//! protocols. The Ryoku/Quickshell bar hosts the icon and renders the menu.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_channel::Sender;
use zbus::blocking::Connection;
use zbus::zvariant::{Array, Dict, OwnedObjectPath, OwnedValue, StructureBuilder, Value};

use zapret_hub_core::{
    TRAY_ICON_SIZE, TrayAction, TrayMenuItem, TrayMenuKind, TrayState, build_tray_menu,
    find_tray_item, tray_action_for, tray_icon_argb,
};

type Props = HashMap<String, Value<'static>>;
type MenuNode = (i32, Props, Vec<Value<'static>>);
type IconPixmap = Vec<(i32, i32, Vec<u8>)>;
type ToolTip = (String, IconPixmap, String, String);

fn icon_pixmap() -> IconPixmap {
    vec![(
        TRAY_ICON_SIZE as i32,
        TRAY_ICON_SIZE as i32,
        tray_icon_argb(),
    )]
}

fn layout_node(item: &TrayMenuItem) -> MenuNode {
    let mut props: Props = HashMap::new();
    if !item.label.is_empty() {
        props.insert("label".to_string(), Value::from(item.label.clone()));
    }
    props.insert("enabled".to_string(), Value::from(item.enabled));
    props.insert("visible".to_string(), Value::from(true));
    match item.kind {
        TrayMenuKind::Separator => {
            props.insert("type".to_string(), Value::from("separator"));
        }
        TrayMenuKind::Submenu => {
            props.insert("children-display".to_string(), Value::from("submenu"));
        }
        TrayMenuKind::Radio { checked } => {
            props.insert("toggle-type".to_string(), Value::from("radio"));
            props.insert(
                "toggle-state".to_string(),
                Value::from(if checked { 1i32 } else { 0 }),
            );
        }
        TrayMenuKind::Standard => {}
    }

    let children = item
        .children
        .iter()
        .map(|child| {
            let (id, child_props, child_children) = layout_node(child);
            let structure = StructureBuilder::new()
                .append_field(Value::from(id))
                .append_field(Value::Dict(Dict::from(child_props)))
                .append_field(Value::Array(Array::from(child_children)))
                .build()
                .expect("menu nodes have three fields");
            Value::Structure(structure)
        })
        .collect();

    (item.id, props, children)
}

struct StatusNotifierItem {
    state: Arc<Mutex<TrayState>>,
    actions: Sender<TrayAction>,
}

#[zbus::interface(name = "org.kde.StatusNotifierItem")]
impl StatusNotifierItem {
    #[zbus(property)]
    fn category(&self) -> &str {
        "ApplicationStatus"
    }

    #[zbus(property)]
    fn id(&self) -> &str {
        "zapret-hub"
    }

    #[zbus(property)]
    fn title(&self) -> String {
        let active = self
            .state
            .lock()
            .map(|state| state.service_active)
            .unwrap_or(false);
        if active {
            "zapret-hub — zapret2 active".to_string()
        } else {
            "zapret-hub — zapret2 inactive".to_string()
        }
    }

    #[zbus(property)]
    fn status(&self) -> &str {
        "Active"
    }

    #[zbus(property)]
    fn window_id(&self) -> u32 {
        0
    }

    #[zbus(property)]
    fn icon_name(&self) -> &str {
        ""
    }

    #[zbus(property)]
    fn icon_pixmap(&self) -> IconPixmap {
        icon_pixmap()
    }

    #[zbus(property)]
    fn overlay_icon_name(&self) -> &str {
        ""
    }

    #[zbus(property)]
    fn overlay_icon_pixmap(&self) -> IconPixmap {
        Vec::new()
    }

    #[zbus(property)]
    fn attention_icon_name(&self) -> &str {
        ""
    }

    #[zbus(property)]
    fn attention_icon_pixmap(&self) -> IconPixmap {
        Vec::new()
    }

    #[zbus(property)]
    fn attention_movie_name(&self) -> &str {
        ""
    }

    #[zbus(property)]
    fn tool_tip(&self) -> ToolTip {
        let (title, description) = self
            .state
            .lock()
            .map(|state| {
                if state.service_active {
                    (
                        "zapret2 is active".to_string(),
                        "Click to open zapret-hub".to_string(),
                    )
                } else {
                    (
                        "zapret2 is inactive".to_string(),
                        "Click to open zapret-hub".to_string(),
                    )
                }
            })
            .unwrap_or_else(|_| ("zapret-hub".to_string(), String::new()));
        (title, icon_pixmap(), description, String::new())
    }

    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn menu(&self) -> OwnedObjectPath {
        OwnedObjectPath::try_from("/MenuBar").expect("/MenuBar is a valid object path")
    }

    fn activate(&self, _x: i32, _y: i32) {
        let _ = self.actions.send_blocking(TrayAction::Open);
    }

    fn secondary_activate(&self, _x: i32, _y: i32) {}

    fn context_menu(&self, _x: i32, _y: i32) {}

    fn scroll(&self, _delta: i32, _orientation: &str) {}
}

struct Menu {
    state: Arc<Mutex<TrayState>>,
    actions: Sender<TrayAction>,
}

#[zbus::interface(name = "com.canonical.dbusmenu")]
impl Menu {
    #[zbus(property)]
    fn version(&self) -> u32 {
        3
    }

    #[zbus(property)]
    fn status(&self) -> &str {
        "normal"
    }

    #[zbus(property)]
    fn text_direction(&self) -> &str {
        "ltr"
    }

    #[zbus(property)]
    fn icon_theme_path(&self) -> Vec<String> {
        Vec::new()
    }

    fn get_layout(
        &self,
        parent_id: i32,
        _recursion_depth: i32,
        _property_names: Vec<String>,
    ) -> (u32, MenuNode) {
        let state = self.state.lock().expect("tray state poisoned");
        let menu = build_tray_menu(&state);
        let node = if parent_id == 0 {
            &menu
        } else {
            find_tray_item(&menu, parent_id).unwrap_or(&menu)
        };
        (state.revision, layout_node(node))
    }

    fn get_group_properties(
        &self,
        ids: Vec<i32>,
        _property_names: Vec<String>,
    ) -> Vec<(i32, Props)> {
        let state = self.state.lock().expect("tray state poisoned");
        let menu = build_tray_menu(&state);
        ids.iter()
            .filter_map(|id| {
                let item = find_tray_item(&menu, *id)?;
                let (id, props, _) = layout_node(item);
                Some((id, props))
            })
            .collect()
    }

    fn get_property(&self, id: i32, name: String) -> Value<'static> {
        let state = self.state.lock().expect("tray state poisoned");
        let menu = build_tray_menu(&state);
        let Some(item) = find_tray_item(&menu, id) else {
            return Value::from("");
        };
        let (_, mut props, _) = layout_node(item);
        props.remove(&name).unwrap_or_else(|| Value::from(""))
    }

    fn event(&self, id: i32, event_id: String, _data: OwnedValue, _timestamp: u32) {
        if !matches!(event_id.as_str(), "clicked" | "activated") {
            return;
        }
        let state = self.state.lock().expect("tray state poisoned");
        let menu = build_tray_menu(&state);
        if let Some(action) = tray_action_for(&menu, id) {
            let _ = self.actions.send_blocking(action);
        }
    }

    fn about_to_show(&self, _id: i32) -> bool {
        true
    }

    fn about_to_show_group(&self, _ids: Vec<i32>) -> (Vec<i32>, Vec<i32>) {
        (Vec::new(), Vec::new())
    }
}

/// Starts the tray thread. `available` becomes `true` once the watcher accepts
/// the item, which lets the window close handler know it may minimize instead
/// of quitting.
pub fn spawn(
    state: Arc<Mutex<TrayState>>,
    actions: Sender<TrayAction>,
    updates: async_channel::Receiver<()>,
    available: Arc<AtomicBool>,
) {
    let _ = std::thread::Builder::new()
        .name("zapret-hub-tray".to_string())
        .spawn(move || {
            let mut reported = false;
            loop {
                match register(&state, &actions, &updates, &available) {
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

fn register(
    state: &Arc<Mutex<TrayState>>,
    actions: &Sender<TrayAction>,
    updates: &async_channel::Receiver<()>,
    available: &Arc<AtomicBool>,
) -> Result<(), Box<dyn std::error::Error>> {
    let connection = Connection::session()?;
    let item = StatusNotifierItem {
        state: state.clone(),
        actions: actions.clone(),
    };
    let menu = Menu {
        state: state.clone(),
        actions: actions.clone(),
    };
    connection.object_server().at("/StatusNotifierItem", item)?;
    connection.object_server().at("/MenuBar", menu)?;

    let name = format!("org.kde.StatusNotifierItem-{}-1", std::process::id());
    connection.request_name(name.as_str())?;
    connection.call_method(
        Some("org.kde.StatusNotifierWatcher"),
        "/StatusNotifierWatcher",
        Some("org.kde.StatusNotifierWatcher"),
        "RegisterStatusNotifierItem",
        &name,
    )?;

    available.store(true, Ordering::Relaxed);
    loop {
        if updates.recv_blocking().is_err() {
            break;
        }
        let revision = state.lock().map(|state| state.revision).unwrap_or_default();
        let _ = connection.emit_signal(
            None::<&str>,
            "/MenuBar",
            "com.canonical.dbusmenu",
            "LayoutUpdated",
            &(revision, 0i32),
        );
        let _ = connection.emit_signal(
            None::<&str>,
            "/StatusNotifierItem",
            "org.kde.StatusNotifierItem",
            "NewTitle",
            &(),
        );
        let _ = connection.emit_signal(
            None::<&str>,
            "/StatusNotifierItem",
            "org.kde.StatusNotifierItem",
            "NewToolTip",
            &(),
        );
    }
    Ok(())
}
