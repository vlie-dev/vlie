// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `file:` and `vlie-lib:` URIs at the protocol boundary.
//!
//! A URI is client input, so it is validated before it names a file: only
//! the `file` scheme maps to a path, its percent-escapes must decode to
//! UTF-8, and the path must be absolute. Anything else names no file, and
//! the request or notification carrying it is answered as one about no
//! document. A `vlie-lib` URI names a library class's read-only document
//! (ADR-0448), never a file.

use std::path::{Path, PathBuf};

use gen_lsp_types::Uri;

/// Whether the URI names the file scheme, including malformed file URIs.
pub fn is_file_uri(uri: &str) -> bool {
    uri.split_once(':')
        .is_some_and(|(scheme, _)| scheme.eq_ignore_ascii_case("file"))
}

/// The absolute path `uri` names, or `None` for any URI that isn't a valid
/// `file:` URI of an absolute path.
pub fn to_path(uri: &Uri) -> Option<PathBuf> {
    let path = to_client_path(uri)?;
    path.is_absolute().then_some(path)
}

/// Decode an absolute client file URI before the daemon applies its path map. A POSIX path is
/// rooted but not host-absolute on Windows, so callers must translate it before filesystem use.
pub fn to_client_path(uri: &Uri) -> Option<PathBuf> {
    let decoded = absolute_uri_path(uri, "file", Some("localhost"))?;
    // A Windows path arrives as `/C:/dir/file`.
    let decoded = match decoded.as_bytes() {
        [b'/', drive, b':', ..] if drive.is_ascii_alphabetic() && cfg!(windows) => {
            decoded[1..].to_owned()
        }
        _ => decoded,
    };
    let path = PathBuf::from(decoded);
    path.has_root().then_some(path)
}

/// The scheme of a library class's read-only document (ADR-0448).
pub const LIBRARY_SCHEME: &str = "vlie-lib";

/// The `vlie-lib:` URI of the library document at `path`, as
/// `vlie_ide_declaration_rendering::library::LibraryDocument::path` spells it.
pub fn library(path: &str) -> Uri {
    let mut uri = format!("{LIBRARY_SCHEME}://");
    if !path.starts_with('/') {
        uri.push('/');
    }
    escape_into(&mut uri, path);
    Uri(uri)
}

/// The library document path a `vlie-lib:` URI names, or `None` for a URI
/// of another scheme, with a nonempty authority, or with a relative path.
/// `vlie-lib:///a/B.java` and `vlie-lib:/a/B.java` differ only in the empty
/// authority RFC 3986 lets a client omit, so both name `/a/B.java`.
pub fn library_path(uri: &Uri) -> Option<String> {
    absolute_uri_path(uri, LIBRARY_SCHEME, None)
}

/// Decode a rooted path with an empty or explicitly permitted authority.
fn absolute_uri_path(uri: &Uri, scheme: &str, local_authority: Option<&str>) -> Option<String> {
    let (actual_scheme, rest) = uri.0.split_once(':')?;
    if !actual_scheme.eq_ignore_ascii_case(scheme) {
        return None;
    }
    let path = if let Some(after_slashes) = rest.strip_prefix("//") {
        let path_start = after_slashes.find('/')?;
        let (authority, path) = after_slashes.split_at(path_start);
        if !authority.is_empty()
            && !local_authority.is_some_and(|local| authority.eq_ignore_ascii_case(local))
        {
            return None;
        }
        path
    } else {
        rest
    };
    if !path.starts_with('/')
        || path
            .bytes()
            .any(|byte| matches!(byte, b'?' | b'#' | b' ' | b'\\') || byte.is_ascii_control())
    {
        return None;
    }
    let decoded = percent_decode(path)?;
    (!decoded.contains('\0')).then_some(decoded)
}

/// Where each diagnostic code's documentation page lives.
const DIAGNOSTIC_DOCS: &str = "https://vlie.dev/diagnostics/";

/// The documentation page of diagnostic `code`, such as `J03001`, which a
/// diagnostic's `codeDescription` links.
pub(crate) fn diagnostic_docs(code: &str) -> Uri {
    let mut uri = String::from(DIAGNOSTIC_DOCS);
    escape_into(&mut uri, code);
    Uri(uri)
}

/// The `file:` URI of absolute `path`.
pub fn from_path(path: &Path) -> Uri {
    let raw = path.to_string_lossy();
    let stripped = if let Some(unc) = raw.strip_prefix(r"\\?\UNC\") {
        format!("//{unc}")
    } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
        rest.to_owned()
    } else {
        raw.into_owned()
    };
    let text = if cfg!(windows) || !path.is_absolute() {
        stripped.replace('\\', "/")
    } else {
        stripped
    };
    let mut uri = String::from("file://");
    if !text.starts_with('/') {
        uri.push('/');
    }
    escape_into(&mut uri, &text);
    Uri(uri)
}

/// Append `text` to `uri`, percent-escaping every byte outside the path
/// characters a URI carries as they are.
fn escape_into(uri: &mut String, text: &str) {
    use std::fmt::Write as _;
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' | b':' => {
                uri.push(byte as char);
            }
            other => {
                let _ = write!(uri, "%{other:02X}");
            }
        }
    }
}

fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = text.get(i + 1..i + 3)?;
            // `from_str_radix` also takes a leading sign; an escape is two
            // hex digits.
            if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                return None;
            }
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}
