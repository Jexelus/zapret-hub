use crate::i18n::Language;

/// One strategy offered in the tray menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayStrategy {
    /// Stable preset id.
    pub id: String,
    /// Display name.
    pub name: String,
}

/// Snapshot the tray menu is built from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrayState {
    /// Whether the systemd unit is active.
    pub service_active: bool,
    /// Matched preset id, or `None` for a custom configuration.
    pub active_strategy: Option<String>,
    /// Presets available for switching.
    pub strategies: Vec<TrayStrategy>,
    /// Interface language of the menu labels.
    pub language: Language,
    /// Bumped whenever a visible field changes.
    pub revision: u32,
}

impl TrayState {
    /// Applies a new snapshot, bumping the revision when it differs.
    pub fn update(
        &mut self,
        service_active: bool,
        active_strategy: Option<String>,
        strategies: Vec<TrayStrategy>,
        language: Language,
    ) -> bool {
        let changed = self.service_active != service_active
            || self.active_strategy != active_strategy
            || self.strategies != strategies
            || self.language != language;
        if changed {
            self.revision = self.revision.wrapping_add(1);
        }
        self.service_active = service_active;
        self.active_strategy = active_strategy;
        self.strategies = strategies;
        self.language = language;
        changed
    }
}

/// Action triggered from the tray menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrayAction {
    /// Bring the main window back.
    Open,
    /// Start or stop the systemd unit.
    ToggleService,
    /// Restart the systemd unit.
    RestartService,
    /// Install a preset by id.
    ApplyStrategy(String),
    /// Exit the app.
    Quit,
}

/// Visual kind of a tray menu entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayMenuKind {
    /// Plain clickable entry.
    Standard,
    /// Horizontal rule.
    Separator,
    /// Entry with nested children.
    Submenu,
    /// Radio entry with a check state.
    Radio {
        /// Whether the entry is selected.
        checked: bool,
    },
}

/// One entry in the tray menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayMenuItem {
    /// Stable id used by the DBusMenu protocol.
    pub id: i32,
    /// Visible label (empty for separators).
    pub label: String,
    /// Whether the entry can be clicked.
    pub enabled: bool,
    /// Visual kind.
    pub kind: TrayMenuKind,
    /// Action sent to the app when clicked.
    pub action: Option<TrayAction>,
    /// Nested entries.
    pub children: Vec<TrayMenuItem>,
}

fn tray_item(
    id: i32,
    label: &str,
    enabled: bool,
    kind: TrayMenuKind,
    action: Option<TrayAction>,
) -> TrayMenuItem {
    TrayMenuItem {
        id,
        label: label.to_string(),
        enabled,
        kind,
        action,
        children: Vec::new(),
    }
}

fn tray_separator(id: i32) -> TrayMenuItem {
    tray_item(id, "", false, TrayMenuKind::Separator, None)
}

/// Builds the tray menu with stable ids for the current state.
pub fn build_tray_menu(state: &TrayState) -> TrayMenuItem {
    let language = state.language;
    let mut strategies = Vec::with_capacity(state.strategies.len());
    for (index, strategy) in state.strategies.iter().enumerate() {
        let checked = state.active_strategy.as_deref() == Some(strategy.id.as_str());
        strategies.push(tray_item(
            100 + index as i32,
            &strategy.name,
            true,
            TrayMenuKind::Radio { checked },
            Some(TrayAction::ApplyStrategy(strategy.id.clone())),
        ));
    }
    if strategies.is_empty() {
        strategies.push(tray_item(
            99,
            language.pick("No presets", "Нет пресетов"),
            false,
            TrayMenuKind::Standard,
            None,
        ));
    }

    let mut strategies_menu = tray_item(
        20,
        language.pick("Strategies", "Стратегии"),
        true,
        TrayMenuKind::Submenu,
        None,
    );
    strategies_menu.children = strategies;

    TrayMenuItem {
        id: 0,
        label: String::new(),
        enabled: true,
        kind: TrayMenuKind::Submenu,
        action: None,
        children: vec![
            tray_item(
                1,
                language.pick("Open zapret-hub", "Открыть zapret-hub"),
                true,
                TrayMenuKind::Standard,
                Some(TrayAction::Open),
            ),
            tray_separator(2),
            tray_item(
                10,
                if state.service_active {
                    language.pick("zapret2: active", "zapret2: работает")
                } else {
                    language.pick("zapret2: inactive", "zapret2: остановлен")
                },
                false,
                TrayMenuKind::Standard,
                None,
            ),
            tray_item(
                11,
                if state.service_active {
                    language.pick("Stop zapret2", "Остановить zapret2")
                } else {
                    language.pick("Start zapret2", "Запустить zapret2")
                },
                true,
                TrayMenuKind::Standard,
                Some(TrayAction::ToggleService),
            ),
            tray_item(
                12,
                language.pick("Restart zapret2", "Перезапустить zapret2"),
                true,
                TrayMenuKind::Standard,
                Some(TrayAction::RestartService),
            ),
            tray_separator(13),
            strategies_menu,
            tray_separator(900),
            tray_item(
                901,
                language.pick("Quit zapret-hub", "Выйти из zapret-hub"),
                true,
                TrayMenuKind::Standard,
                Some(TrayAction::Quit),
            ),
        ],
    }
}

/// Finds a menu entry by id, including nested children.
pub fn find_tray_item(root: &TrayMenuItem, id: i32) -> Option<&TrayMenuItem> {
    if root.id == id {
        return Some(root);
    }
    root.children
        .iter()
        .find_map(|child| find_tray_item(child, id))
}

/// Returns the action bound to a menu id, if any.
pub fn tray_action_for(root: &TrayMenuItem, id: i32) -> Option<TrayAction> {
    find_tray_item(root, id).and_then(|item| item.action.clone())
}

/// Size of the generated tray icon in pixels.
pub const TRAY_ICON_SIZE: u32 = 24;

/// Generates a 24x24 ARGB32 power-symbol icon.
///
/// The bytes are in network byte order (`A, R, G, B`), which is what the
/// StatusNotifierItem `IconPixmap` property expects.
pub fn tray_icon_argb() -> Vec<u8> {
    let size = TRAY_ICON_SIZE;
    let mut data = vec![0u8; (size * size * 4) as usize];
    let center = (size as f32 - 1.0) / 2.0;
    for y in 0..size {
        for x in 0..size {
            let dx = x as f32 - center;
            let dy = y as f32 - center;
            let radius = (dx * dx + dy * dy).sqrt();
            let ring = (8.5..=10.5).contains(&radius) && !(dx.abs() < 2.0 && dy < -2.0);
            let stem = dx.abs() <= 1.3 && (-1.0..=5.5).contains(&dy);
            let (a, r, g, b) = if ring || stem {
                (255u8, 34u8, 197u8, 94u8)
            } else if radius <= 11.0 {
                (255u8, 15u8, 23u8, 42u8)
            } else {
                (0u8, 0u8, 0u8, 0u8)
            };
            let offset = ((y * size + x) * 4) as usize;
            data[offset] = a;
            data[offset + 1] = r;
            data[offset + 2] = g;
            data[offset + 3] = b;
        }
    }
    data
}

/// Generates a single-image ICO file for the Windows notification area.
///
/// The ICO wraps a 32-bit BGRA DIB and an empty AND mask; alpha handles the
/// transparent corners. Windows loads the image part with
/// `CreateIconFromResourceEx`.
pub fn tray_icon_ico() -> Vec<u8> {
    let size = TRAY_ICON_SIZE;
    let argb = tray_icon_argb();
    let xor_size = (size * size * 4) as usize;
    let mask_row = (size.div_ceil(32) * 4) as usize;
    let mask_size = mask_row * size as usize;
    let image_size = 40 + xor_size + mask_size;

    let mut ico = Vec::with_capacity(22 + image_size);
    // ICONDIR
    ico.extend_from_slice(&0u16.to_le_bytes());
    ico.extend_from_slice(&1u16.to_le_bytes());
    ico.extend_from_slice(&1u16.to_le_bytes());
    // ICONDIRENTRY
    ico.push(size as u8);
    ico.push(size as u8);
    ico.push(0);
    ico.push(0);
    ico.extend_from_slice(&1u16.to_le_bytes());
    ico.extend_from_slice(&32u16.to_le_bytes());
    ico.extend_from_slice(&(image_size as u32).to_le_bytes());
    ico.extend_from_slice(&22u32.to_le_bytes());
    // BITMAPINFOHEADER; height is doubled for the XOR and AND parts.
    ico.extend_from_slice(&40u32.to_le_bytes());
    ico.extend_from_slice(&(size as i32).to_le_bytes());
    ico.extend_from_slice(&((size as i32) * 2).to_le_bytes());
    ico.extend_from_slice(&1u16.to_le_bytes());
    ico.extend_from_slice(&32u16.to_le_bytes());
    ico.extend_from_slice(&0u32.to_le_bytes());
    ico.extend_from_slice(&(xor_size as u32).to_le_bytes());
    ico.extend_from_slice(&[0u8; 16]);

    // DIB rows are bottom-up and use BGRA.
    for y in (0..size).rev() {
        for x in 0..size {
            let offset = ((y * size + x) * 4) as usize;
            let (a, r, g, b) = (
                argb[offset],
                argb[offset + 1],
                argb[offset + 2],
                argb[offset + 3],
            );
            ico.extend_from_slice(&[b, g, r, a]);
        }
    }
    ico.resize(ico.len() + mask_size, 0);
    ico
}

/// Extracts the workspace name from `hyprctl -j activeworkspace` output.
pub fn parse_hypr_workspace_name(json: &str) -> Option<String> {
    const KEY: &str = "\"name\"";
    let start = json.find(KEY)? + KEY.len();
    let rest = json[start..].trim_start().strip_prefix(':')?;
    let rest = rest.trim_start().strip_prefix('"')?;
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}
