use crate::prelude::*;

pub(crate) fn strip_quotes(value: &str) -> &str {
    if value.len() >= 2
        && ((value.starts_with('"') && value.ends_with('"'))
            || (value.starts_with('\'') && value.ends_with('\'')))
    {
        &value[1..value.len() - 1]
    } else {
        value
    }
}

pub(crate) fn resolve_path(value: &str, dir: &Path) -> PathBuf {
    let expanded = expand_env_path(value);
    let path = Path::new(&expanded);
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        dir.join(path)
    }
}

/// Expands `%NAME%` environment references in a manifest path.
///
/// Unknown variables are kept literally, so a bundle still loads on a platform
/// where the variable does not exist.
pub(crate) fn expand_env_path(value: &str) -> String {
    let mut result = String::new();
    let mut rest = value;

    while let Some(start) = rest.find('%') {
        result.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(end) = after.find('%') else {
            result.push_str(&rest[start..]);
            return result;
        };

        let name = &after[..end];
        if let Some(var) = std::env::var_os(name) {
            result.push_str(&var.to_string_lossy());
        } else {
            result.push('%');
            result.push_str(name);
            result.push('%');
        }
        rest = &after[end + 1..];
    }
    result.push_str(rest);
    result
}

/// Joins lines that end with `\` so long values can span several lines.
///
/// The continuation marker and the surrounding whitespace are removed, and the
/// pieces are joined with a single space.
pub(crate) fn logical_lines(text: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut pending = String::new();

    for raw in text.lines() {
        let line = raw.trim();
        let continues = line.ends_with('\\');
        let part = line.trim_end_matches('\\').trim();

        if pending.is_empty() {
            if continues {
                pending.push_str(part);
            } else {
                lines.push(part.to_string());
            }
        } else {
            pending.push(' ');
            pending.push_str(part);
            if !continues {
                lines.push(std::mem::take(&mut pending));
            }
        }
    }

    if !pending.is_empty() {
        lines.push(pending);
    }
    lines
}
