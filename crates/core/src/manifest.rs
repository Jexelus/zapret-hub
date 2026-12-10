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
    let path = Path::new(value);
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        dir.join(path)
    }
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
