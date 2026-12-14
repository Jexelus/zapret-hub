use crate::*;

/// A named set of `nfqws2` arguments — a DPI bypass strategy preset.
///
/// Strategies are shipped under `engines/<id>/strategies/*.strategy` and can
/// also be downloaded from a git repository, so the same format describes a
/// bundled preset and a remotely maintained one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Strategy {
    /// Stable identifier, unique within a strategy list.
    pub id: String,
    /// Human-readable name shown in the UI.
    pub name: String,
    /// One-line explanation of what the strategy does.
    pub description: String,
    /// Raw `nfqws2` option string, including `--new` profile separators.
    pub args: String,
}

impl Strategy {
    /// Parses a strategy manifest.
    ///
    /// Format: one `key = value` per line, `#` starts a comment line. A line
    /// ending with `\` continues the value on the next line, which keeps long
    /// `nfqws2` option strings readable. `args` is required and may contain
    /// `=`. Missing `id` falls back to `fallback_id` (normally the file stem),
    /// and `name` falls back to the id.
    pub fn from_manifest(text: &str, fallback_id: &str) -> Option<Self> {
        let mut id = None;
        let mut name = None;
        let mut description = None;
        let mut args = None;

        let lines = logical_lines(text);
        for line in &lines {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = strip_quotes(value.trim());
            match key.trim() {
                "id" => id = Some(value),
                "name" => name = Some(value),
                "description" => description = Some(value),
                "args" => args = Some(value),
                _ => {}
            }
        }

        let id = id.filter(|value| !value.is_empty()).unwrap_or(fallback_id);
        let args = args.filter(|value| !value.trim().is_empty())?;
        if id.trim().is_empty() {
            return None;
        }

        Some(Self {
            name: name
                .filter(|value| !value.is_empty())
                .unwrap_or(id)
                .to_string(),
            id: id.to_string(),
            description: description.unwrap_or_default().to_string(),
            args: args.to_string(),
        })
    }

    /// Argument preview shortened to at most `max_chars` characters.
    pub fn args_preview(&self, max_chars: usize) -> String {
        if self.args.chars().count() <= max_chars {
            return self.args.clone();
        }
        let mut preview: String = self.args.chars().take(max_chars).collect();
        preview.push('…');
        preview
    }

    /// Expands engine-relative placeholders in [`Self::args`].
    ///
    /// Bundled strategies use `<ENGINE>`, `<LISTS>`, `<LUA>` and `<BIN>` so the
    /// same manifest works from the source tree and from an installed bundle.
    pub fn expand_args(&self, engine: &Engine) -> String {
        expand_strategy_args(&self.args, engine)
    }
}

/// Replaces `<ENGINE>`, `<LISTS>`, `<LUA>` and `<BIN>` with paths inside
/// `engine`.
pub fn expand_strategy_args(args: &str, engine: &Engine) -> String {
    let root = engine.root.to_string_lossy();
    let lists = engine.root.join("lists").to_string_lossy().into_owned();
    let lua = engine.root.join("lua").to_string_lossy().into_owned();
    let bin = engine.root.join("bin").to_string_lossy().into_owned();
    let hostlist = format!(
        "--hostlist={}",
        engine.root.join("lists/list-general.txt").display()
    );
    args.replace("<ENGINE>", &root)
        .replace("<LISTS>", &lists)
        .replace("<LUA>", &lua)
        .replace("<BIN>", &bin)
        .replace("<HOSTLIST_NOAUTO>", &hostlist)
        .replace("<HOSTLIST>", &hostlist)
}

/// Splits an option string into arguments.
///
/// Whitespace separates arguments; double and single quotes group text and are
/// removed. A backslash escapes whitespace, a quote or another backslash;
/// other backslashes are kept literally, so Windows paths survive instead of
/// losing their separators.
pub fn split_args(args: &str) -> Vec<String> {
    let mut result = Vec::new();
    let mut current = String::new();
    let mut has_current = false;
    let mut quote: Option<char> = None;
    let mut chars = args.chars().peekable();

    while let Some(ch) = chars.next() {
        let backslash_escape = ch == '\\'
            && chars
                .peek()
                .is_some_and(|next| next.is_whitespace() || matches!(next, '"' | '\'' | '\\'));

        match quote {
            Some(active) => {
                if ch == active {
                    quote = None;
                } else if backslash_escape && active == '"' {
                    if let Some(next) = chars.next() {
                        current.push(next);
                    }
                } else {
                    current.push(ch);
                }
            }
            None => match ch {
                ' ' | '\t' | '\n' => {
                    if has_current {
                        result.push(std::mem::take(&mut current));
                        has_current = false;
                    }
                }
                '"' | '\'' => {
                    quote = Some(ch);
                    has_current = true;
                }
                '\\' if backslash_escape => {
                    if let Some(next) = chars.next() {
                        current.push(next);
                    }
                    has_current = true;
                }
                _ => {
                    current.push(ch);
                    has_current = true;
                }
            },
        }
    }

    if has_current {
        result.push(current);
    }
    result
}

/// NFQUEUE number used by validation. No firewall rule is installed, so the
/// queue is never fed any packet.
pub const VALIDATION_QUEUE: u16 = 20_000;

/// Result of validating one strategy with `nfqws2 --dry-run`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StrategyValidation {
    /// Id of the validated strategy.
    pub id: String,
    /// Whether `nfqws2` accepted the parameters.
    pub ok: bool,
    /// Success note or the last error line.
    pub message: String,
}

/// Validates a strategy without touching the running service.
///
/// Runs the engine with `--dry-run --qnum=<VALIDATION_QUEUE>` and the strategy's
/// expanded arguments. `nfqws2` parses the options, loads the Lua helpers and
/// checks that every host list/ipset exists, then exits. It needs no root, no
/// firewall rule and no queue, so the current strategy keeps running untouched.
pub fn validate_strategy<R: CommandRunner>(
    runner: &R,
    engine: &Engine,
    strategy: &Strategy,
) -> StrategyValidation {
    let expanded = strategy.expand_args(engine);
    let mut argv = vec![
        "--dry-run".to_string(),
        format!("--qnum={VALIDATION_QUEUE}"),
    ];
    argv.extend(split_args(&expanded));
    let args: Vec<&str> = argv.iter().map(String::as_str).collect();

    let binary = engine.binary.to_string_lossy();
    let outcome = runner.run(&binary, &args);
    let message = if outcome.success {
        "parameters verified".to_string()
    } else {
        last_line(&outcome.stderr)
            .or_else(|| last_line(&outcome.stdout))
            .unwrap_or_else(|| "validation failed".to_string())
    };

    StrategyValidation {
        id: strategy.id.clone(),
        ok: outcome.success,
        message,
    }
}

fn last_line(text: &str) -> Option<String> {
    text.lines()
        .rev()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_string)
}

/// Strategy currently configured in the engine's config file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveStrategy {
    /// Preset name, or `Custom configuration` when nothing matched.
    pub name: String,
    /// Matched preset id, when the config equals a known preset.
    pub matched: Option<String>,
    /// Number of profiles in the configured strategy.
    pub profiles: usize,
}

impl ActiveStrategy {
    /// Short label for the UI.
    pub fn label(&self, language: Language) -> String {
        match &self.matched {
            Some(_) => self.name.clone(),
            None => match language {
                Language::English => format!("custom · {} profiles", self.profiles),
                Language::Russian => {
                    let word = plural_ru(self.profiles, "профиль", "профиля", "профилей");
                    format!("своя · {} {word}", self.profiles)
                }
            },
        }
    }
}

/// Extracts the `NFQWS2_OPT` value from a zapret2 config file.
///
/// Handles quoted values that span several lines, single-quoted values and a
/// bare value terminated by the end of the line.
pub fn parse_nfqws2_opt(text: &str) -> Option<String> {
    const KEY: &str = "NFQWS2_OPT=";
    let start = text.find(KEY)? + KEY.len();
    let rest = text[start..].trim_start_matches([' ', '\t']);
    let quote = rest.chars().next()?;

    if quote == '"' || quote == '\'' {
        let mut value = String::new();
        let mut chars = rest[quote.len_utf8()..].chars();
        while let Some(ch) = chars.next() {
            if ch == quote {
                return Some(value);
            }
            if ch == '\\' && quote == '"' {
                if let Some(next) = chars.next() {
                    value.push(next);
                }
            } else {
                value.push(ch);
            }
        }
        Some(value)
    } else {
        rest.lines().next().map(|line| line.trim().to_string())
    }
}

/// Joins a Windows strategy record (one argument per line) into a string.
///
/// Blank lines are ignored. Returns `None` when the file has no arguments.
pub fn parse_args_file(text: &str) -> Option<String> {
    let args: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    if args.is_empty() {
        None
    } else {
        Some(args.join(" "))
    }
}

/// Reads the configured strategy and matches it against the known presets.
///
/// Linux reads `NFQWS2_OPT` from the zapret2 config, while Windows reads the
/// one-argument-per-line service record. Both the raw preset arguments (with
/// placeholders) and the expanded arguments are compared, so a config written
/// by either path is recognised. A config that matches nothing is reported as
/// a custom strategy.
pub fn read_active_strategy(engine: &Engine, strategies: &[Strategy]) -> Option<ActiveStrategy> {
    let installed = match engine.platform {
        Platform::Linux => engine_at_root(engine, &strategy_install_root(engine)),
        Platform::Windows => windows_service_engine(engine),
    };
    read_active_strategy_with(engine, Some(&installed), strategies)
}

/// [`read_active_strategy`] with an explicit engine used to expand placeholders.
///
/// The Windows service is usually installed into `%ProgramData%\zapret` while
/// the UI may run from a downloaded bundle. The service record then contains
/// paths of the installed engine, so matching it only against the bundle would
/// report every applied preset as a custom configuration.
pub(crate) fn read_active_strategy_with(
    engine: &Engine,
    installed: Option<&Engine>,
    strategies: &[Strategy],
) -> Option<ActiveStrategy> {
    let text = std::fs::read_to_string(&engine.config).ok()?;
    let args = match engine.platform {
        Platform::Linux => parse_nfqws2_opt(&text)?,
        Platform::Windows => parse_args_file(&text)?,
    };
    let normalized = normalize_args(&args);
    if normalized.is_empty() {
        return None;
    }

    let profiles = normalized.matches("--new").count() + 1;
    for strategy in strategies {
        let installed_matches = installed.is_some_and(|installed| {
            normalized == normalize_args(&strategy.expand_args(installed))
        });
        if normalized == normalize_args(&strategy.args)
            || normalized == normalize_args(&strategy.expand_args(engine))
            || installed_matches
        {
            return Some(ActiveStrategy {
                name: strategy.name.clone(),
                matched: Some(strategy.id.clone()),
                profiles,
            });
        }
    }

    Some(ActiveStrategy {
        name: "Custom configuration".to_string(),
        matched: None,
        profiles,
    })
}

fn normalize_args(args: &str) -> String {
    args.replace(['"', '\''], "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
