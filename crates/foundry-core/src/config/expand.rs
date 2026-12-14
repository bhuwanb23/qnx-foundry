//! Path expansion for config values: `~` and `$VAR` / `${VAR}`.
//!
//! Expansion is done against an explicit environment map, not the live
//! process environment, so tests are deterministic.
//!
//! An unset variable is left as written (for example `$QNX_HOST/usr`).
//! The value then fails the later existence check with a message that
//! names the variable, instead of failing here with no context.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{bail, Result};

/// Expands `~` and environment variables in `raw`.
///
/// `home` is used for `~`; pass `None` to leave `~` untouched.
pub fn expand(raw: &str, env: &BTreeMap<String, String>, home: Option<&Path>) -> Result<PathBuf> {
    let mut out = String::with_capacity(raw.len());

    if raw == "~" {
        match home {
            Some(home) => return Ok(home.to_path_buf()),
            None => return Ok(PathBuf::from(raw)),
        }
    }
    if let Some(rest) = raw.strip_prefix("~/").or_else(|| raw.strip_prefix("~\\")) {
        if let Some(home) = home {
            out.push_str(&home.to_string_lossy());
            out.push('/');
            out.push_str(rest);
            return Ok(PathBuf::from(out));
        }
    }

    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '$' {
            out.push(ch);
            continue;
        }
        match chars.peek() {
            Some('{') => {
                chars.next();
                let mut name = String::new();
                let mut closed = false;
                for c in chars.by_ref() {
                    if c == '}' {
                        closed = true;
                        break;
                    }
                    name.push(c);
                }
                if !closed {
                    bail!("unterminated ${{...}} in config path: {raw}");
                }
                push_var(&mut out, &name, env, raw)?;
            }
            Some(c) if c.is_ascii_alphanumeric() || *c == '_' => {
                let mut name = String::new();
                while let Some(c) = chars.peek().copied() {
                    if c.is_ascii_alphanumeric() || c == '_' {
                        name.push(c);
                        chars.next();
                    } else {
                        break;
                    }
                }
                push_var(&mut out, &name, env, raw)?;
            }
            _ => out.push('$'),
        }
    }

    Ok(PathBuf::from(out))
}

fn push_var(out: &mut String, name: &str, env: &BTreeMap<String, String>, raw: &str) -> Result<()> {
    if name.is_empty() {
        bail!("empty environment variable name in config path: {raw}");
    }
    match env.get(name) {
        Some(value) => out.push_str(value),
        None => {
            out.push('$');
            out.push_str(name);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect()
    }

    #[test]
    fn plain_path_is_unchanged() {
        let got = expand("/opt/qnx/800", &BTreeMap::new(), None).unwrap();
        assert_eq!(got, PathBuf::from("/opt/qnx/800"));
    }

    #[test]
    fn tilde_expands_to_home() {
        let home = Path::new("/home/dev");
        let got = expand("~/qnx", &BTreeMap::new(), Some(home)).unwrap();
        assert_eq!(got, PathBuf::from("/home/dev/qnx"));
    }

    #[test]
    fn bare_tilde_expands_to_home() {
        let got = expand("~", &BTreeMap::new(), Some(Path::new("/home/dev"))).unwrap();
        assert_eq!(got, PathBuf::from("/home/dev"));
    }

    #[test]
    fn dollar_variable_expands() {
        let got = expand(
            "$QNX_HOST/usr/bin",
            &env(&[("QNX_HOST", "/opt/qnx/host")]),
            None,
        )
        .unwrap();
        assert_eq!(got, PathBuf::from("/opt/qnx/host/usr/bin"));
    }

    #[test]
    fn braced_variable_expands() {
        let got = expand(
            "${QNX_TARGET}/usr/lib",
            &env(&[("QNX_TARGET", "/opt/t")]),
            None,
        )
        .unwrap();
        assert_eq!(got, PathBuf::from("/opt/t/usr/lib"));
    }

    #[test]
    fn unknown_variable_stays_literal() {
        let got = expand("$NOPE/bin", &BTreeMap::new(), None).unwrap();
        assert_eq!(got, PathBuf::from("$NOPE/bin"));
    }

    #[test]
    fn unterminated_brace_is_an_error() {
        let err = expand("${QNX_HOST", &BTreeMap::new(), None).unwrap_err();
        assert!(err.to_string().contains("unterminated"));
    }
}
