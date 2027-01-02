// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Blocking JSON-RPC framing for development-tool subprocesses.

use std::io::{BufRead, Read as _, Write};

use anyhow::{Context, Result, ensure};
use serde_json::Value;

/// Maximum LSP header size, excluding the terminating CRLF pair.
/// Matches the server protocol's eight-KiB framing limit.
pub const MAX_HEADER: usize = 8 * 1024;

/// Maximum LSP JSON body size, matching the server protocol's limit.
pub const MAX_BODY: usize = 64 * 1024 * 1024;

fn validate_body_length(length: usize) -> Result<()> {
    ensure!(
        length != 0 && length <= MAX_BODY,
        "invalid Content-Length: {length} (expected 1 through {MAX_BODY})"
    );
    Ok(())
}

/// Reads one LSP frame without consuming bytes belonging to the next frame.
/// A clean EOF between frames returns `None`; a partial frame is an error.
///
/// # Errors
/// Returns a stream, framing, charset, or JSON decoding error.
pub fn read_lsp_frame(input: &mut impl BufRead) -> Result<Option<Value>> {
    let mut length = None;
    let mut header_bytes = 0;
    let mut line = Vec::new();
    loop {
        line.clear();
        // Bound the read itself, including an extra byte that detects an
        // overlong header line. Never allocate from the declared body length.
        let remaining = MAX_HEADER + 4 - header_bytes;
        let limit = u64::try_from(remaining + 1)?;
        let count = (&mut *input).take(limit).read_until(b'\n', &mut line)?;
        if count == 0 {
            ensure!(header_bytes == 0, "server closed stdout mid-header");
            return Ok(None);
        }
        ensure!(count <= remaining, "LSP header exceeds {MAX_HEADER} bytes");
        let field = line
            .strip_suffix(b"\r\n")
            .context("invalid header: expected CRLF")?;
        if field.is_empty() {
            break;
        }
        header_bytes += count;
        ensure!(
            header_bytes <= MAX_HEADER + 2,
            "LSP header exceeds {MAX_HEADER} bytes"
        );
        let text = std::str::from_utf8(field).context("invalid header UTF-8")?;
        let (name, value) = text
            .split_once(':')
            .with_context(|| format!("invalid header: {text:?}"))?;
        let value = value.trim_matches([' ', '\t']);
        if name.eq_ignore_ascii_case("content-length") {
            ensure!(length.is_none(), "duplicate Content-Length header");
            ensure!(
                !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit()),
                "invalid Content-Length: {value}"
            );
            let declared = value.parse::<usize>().context("invalid Content-Length")?;
            validate_body_length(declared)?;
            length = Some(declared);
        } else if name.eq_ignore_ascii_case("content-type") {
            for (parameter, charset) in value
                .split(';')
                .skip(1)
                .filter_map(|parameter| parameter.split_once('='))
            {
                if parameter.trim().eq_ignore_ascii_case("charset") {
                    let charset = charset.trim().trim_matches('"');
                    ensure!(
                        charset.eq_ignore_ascii_case("utf-8")
                            || charset.eq_ignore_ascii_case("utf8"),
                        "unsupported LSP charset: {charset}"
                    );
                }
            }
        }
    }
    let length = length.context("missing Content-Length header")?;
    let mut body = Vec::new();
    let actual = input.take(u64::try_from(length)?).read_to_end(&mut body)?;
    ensure!(actual == length, "server closed stdout mid-message");
    Ok(Some(serde_json::from_slice(&body)?))
}

/// Writes one LSP JSON frame and flushes the stream. Length counts UTF-8 bytes.
///
/// # Errors
/// Returns a serialization, framing-limit, or stream error.
pub fn write_lsp_frame(output: &mut impl Write, message: &Value) -> Result<()> {
    let body = serde_json::to_vec(message)?;
    validate_body_length(body.len())?;
    write!(output, "Content-Length: {}\r\n\r\n", body.len())?;
    output.write_all(&body)?;
    output.flush()?;
    Ok(())
}
