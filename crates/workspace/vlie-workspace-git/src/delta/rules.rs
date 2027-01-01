// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The Git settings of a worktree that change what a checkout writes or what
//! counts as untracked. Git's own files are read; `git` does not start.

use std::path::{Path, PathBuf};

use vlie_project_model::GitDirs;
use vlie_vfs::read_bytes;

/// What may make a checkout's bytes differ from the blob it came from.
#[derive(PartialEq, Eq)]
pub(super) struct Conversion {
    settings: Vec<String>,
    attributes: Vec<Option<Vec<u8>>>,
}

impl Conversion {
    /// The conversion rules of the worktree `dirs`, with the attribute files
    /// at `attribute_files`, relative to its top.
    pub(super) fn read<'a>(
        dirs: &GitDirs,
        attribute_files: impl Iterator<Item = &'a Path>,
    ) -> Conversion {
        let all_lines = config_lines(dirs);
        let attributes_file = all_lines
            .iter()
            .rfind(|line| line.section == "core" && line.key == "attributesfile")
            .and_then(|line| resolve_git_path(dirs, &line.value))
            .and_then(|path| read_bytes(&path).ok());
        let settings = all_lines
            .into_iter()
            .filter(|line| {
                line.section.starts_with("filter")
                    || line.section == "core"
                        && matches!(line.key.as_str(), "autocrlf" | "eol" | "attributesfile")
            })
            .map(|line| format!("{}.{}={}", line.section, line.key, line.value))
            .collect();
        let info = read_bytes(&dirs.common_dir.join("info/attributes")).ok();
        let files = attribute_files.map(|path| read_bytes(&dirs.top.join(path)).ok());
        Conversion {
            settings,
            attributes: [info, attributes_file].into_iter().chain(files).collect(),
        }
    }

    /// Whether a rule can change more than line endings, so that the bytes of
    /// a file say nothing about its blob.
    pub(super) fn rewrites_content(&self) -> bool {
        self.attributes.iter().flatten().any(|text| {
            let text = String::from_utf8_lossy(text);
            ["filter", "ident", "working-tree-encoding"]
                .iter()
                .any(|attribute| text.contains(attribute))
        })
    }
}

/// The file the repository's `core.excludesFile` names, which replaces the
/// user's global one.
pub(super) fn excludes_file(dirs: &GitDirs) -> Option<PathBuf> {
    let value = config_lines(dirs)
        .into_iter()
        .rfind(|line| line.section == "core" && line.key == "excludesfile")?
        .value;
    resolve_git_path(dirs, &value)
}

fn resolve_git_path(dirs: &GitDirs, value: &str) -> Option<PathBuf> {
    Some(match value.strip_prefix("~/") {
        Some(rest) => std::env::home_dir()?.join(rest),
        None => dirs.top.join(value),
    })
}

struct Line {
    section: String,
    key: String,
    value: String,
}

/// Strip `#` or `;` comments outside double quotes, matching Git config syntax.
fn strip_comment(line: &str) -> &str {
    let mut in_quotes = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_quotes => escaped = true,
            '"' => in_quotes = !in_quotes,
            '#' | ';' if !in_quotes => return &line[..idx],
            _ => {}
        }
    }
    line
}

/// The assignments of the repository's and the worktree's configuration, in
/// the order Git applies them. Included files are not followed.
fn config_lines(dirs: &GitDirs) -> Vec<Line> {
    let files = [
        dirs.common_dir.join("config"),
        dirs.git_dir.join("config.worktree"),
    ];
    let mut lines = Vec::new();
    for file in files {
        let Some(text) = read_bytes(&file)
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
        else {
            continue;
        };
        let mut section = String::new();
        for raw in text.lines() {
            let line = strip_comment(raw).trim();
            if line.is_empty() {
                continue;
            }
            if let Some(header) = line.strip_prefix('[') {
                if let Some((name, _)) = header.split_once(']') {
                    section = name.trim().to_ascii_lowercase();
                } else {
                    section = header.trim().to_ascii_lowercase();
                }
            } else if let Some((key, value)) = line.split_once('=') {
                lines.push(Line {
                    section: section.clone(),
                    key: key.trim().to_ascii_lowercase(),
                    value: value.trim().trim_matches('"').to_string(),
                });
            }
        }
    }
    lines
}
