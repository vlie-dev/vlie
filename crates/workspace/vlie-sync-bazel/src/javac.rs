// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shell-tokenization and option parsing for Bazel `javac_options`.

/// Parsed Java version levels and extra metadata extracted from `javac_options`.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ParsedJavacOptions {
    pub release: Option<u8>,
    pub source: Option<u8>,
    pub target: Option<u8>,
    pub output_dir: Option<String>,
    pub processors: Vec<String>,
    pub has_processor_path: bool,
    pub has_boot_class_path: bool,
    pub has_system: bool,
}

fn parse_java_level(raw: &str) -> Option<u8> {
    let trimmed = raw.trim();
    trimmed.strip_prefix("1.").unwrap_or(trimmed).parse().ok()
}

/// Tokenize Bazel's shell-escaped `javac_options` strings when the aspect did
/// not already tokenize them with `ctx.tokenize`.
pub fn tokenize_javac_options(raw: &[String], already_tokenized: bool) -> Vec<String> {
    if already_tokenized {
        return raw.to_vec();
    }
    let mut out = Vec::with_capacity(raw.len());
    for entry in raw {
        tokenize_shell_words(entry, &mut out);
    }
    out
}

/// Split one shell-escaped option string (matching `rules_java`'s
/// `_shell_escape` / POSIX word splitting) into discrete tokens.
fn tokenize_shell_words(input: &str, out: &mut Vec<String>) {
    let mut current = String::new();
    let mut in_token = false;
    let mut in_single = false;
    let mut in_double = false;
    let mut chars = input.chars().peekable();

    while let Some(ch) = chars.next() {
        if in_single {
            if ch == '\'' {
                in_single = false;
            } else {
                current.push(ch);
            }
            continue;
        }
        if in_double {
            if ch == '"' {
                in_double = false;
            } else if ch == '\\' {
                if let Some(&next) = chars.peek()
                    && matches!(next, '"' | '\\' | '$' | '`')
                {
                    chars.next();
                    current.push(next);
                } else {
                    current.push(ch);
                }
            } else {
                current.push(ch);
            }
            continue;
        }
        match ch {
            '\'' => {
                in_single = true;
                in_token = true;
            }
            '"' => {
                in_double = true;
                in_token = true;
            }
            '\\' => {
                in_token = true;
                if let Some(next) = chars.next() {
                    current.push(next);
                }
            }
            c if c.is_ascii_whitespace() => {
                if in_token {
                    out.push(std::mem::take(&mut current));
                    in_token = false;
                }
            }
            other => {
                in_token = true;
                current.push(other);
            }
        }
    }
    if in_token {
        out.push(current);
    }
}

pub fn parse_javac_options(opts: &[String]) -> ParsedJavacOptions {
    let mut parsed = ParsedJavacOptions::default();
    let mut i = 0;
    while i < opts.len() {
        let arg = opts[i].as_str();
        if arg == "--release" {
            if let Some(val) = opts.get(i + 1) {
                parsed.release = parse_java_level(val);
                i += 2;
                continue;
            }
        } else if let Some(val) = arg.strip_prefix("--release=") {
            parsed.release = parse_java_level(val);
        } else if matches!(arg, "-source" | "--source") {
            if let Some(val) = opts.get(i + 1) {
                parsed.source = parse_java_level(val);
                i += 2;
                continue;
            }
        } else if let Some(val) = arg
            .strip_prefix("-source=")
            .or_else(|| arg.strip_prefix("--source="))
        {
            parsed.source = parse_java_level(val);
        } else if matches!(arg, "-target" | "--target") {
            if let Some(val) = opts.get(i + 1) {
                parsed.target = parse_java_level(val);
                i += 2;
                continue;
            }
        } else if let Some(val) = arg
            .strip_prefix("-target=")
            .or_else(|| arg.strip_prefix("--target="))
        {
            parsed.target = parse_java_level(val);
        } else if arg == "-d" {
            if let Some(val) = opts.get(i + 1) {
                parsed.output_dir = Some(val.clone());
                i += 2;
                continue;
            }
        } else if arg == "-processor" {
            if let Some(val) = opts.get(i + 1) {
                for proc in val.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                    if !parsed.processors.iter().any(|p| p == proc) {
                        parsed.processors.push(proc.to_owned());
                    }
                }
                i += 2;
                continue;
            }
        } else if matches!(
            arg,
            "-processorpath" | "--processor-path" | "--processor-module-path"
        ) || arg.starts_with("-processorpath=")
            || arg.starts_with("--processor-path=")
            || arg.starts_with("--processor-module-path=")
        {
            parsed.has_processor_path = true;
        } else if matches!(arg, "-bootclasspath" | "--boot-class-path")
            || arg.starts_with("-bootclasspath=")
            || arg.starts_with("--boot-class-path=")
            || arg.starts_with("-Xbootclasspath:")
        {
            parsed.has_boot_class_path = true;
        } else if arg == "--system" || arg.starts_with("--system=") {
            parsed.has_system = true;
        }
        i += if vlie_core::javac_option_takes_value(arg) {
            2
        } else {
            1
        };
    }
    parsed
}
