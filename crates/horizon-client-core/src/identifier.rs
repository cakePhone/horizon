//! Resource identifiers (`Identifier`).

#[inline]
fn is_ns_byte(b: u8) -> bool {
    b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'.' | b'-')
}

#[inline]
fn is_path_byte(b: u8) -> bool {
    b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'.' | b'-' | b'/')
}

#[inline]
fn with_default_namespace(path: &str) -> String {
    const PREFIX: &str = "minecraft:";
    let mut out = String::with_capacity(PREFIX.len() + path.len());
    out.push_str(PREFIX);
    out.push_str(path);
    out
}

/// Identifier.parse: `ns:path` or `path`, validated.
pub fn parse_identifier(raw: &str) -> Option<String> {
    identifier(raw, |ns| ns != "..")
}

/// `Identifier.CODEC` parsing an entity id: lowercase namespace and path
/// characters, `minecraft` when the namespace is left out.
pub fn normalize_id(s: &str) -> Option<String> {
    identifier(s, |_| true)
}

fn identifier(raw: &str, namespace_allowed: impl FnOnce(&str) -> bool) -> Option<String> {
    match raw.split_once(':') {
        Some(("", path)) => path
            .bytes()
            .all(is_path_byte)
            .then(|| with_default_namespace(path)),
        Some((ns, path)) => {
            (namespace_allowed(ns) && ns.bytes().all(is_ns_byte) && path.bytes().all(is_path_byte))
                .then(|| raw.to_owned())
        }
        None => raw
            .bytes()
            .all(is_path_byte)
            .then(|| with_default_namespace(raw)),
    }
}
