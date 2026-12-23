// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `corpus dump`: writes the offline `javac` parse-only manifest that
//! `corpus check` compares Vlie's Java parser with (`REQ-8078`, `REQ-8080`).
//!
//! The manifest needs a JDK, so only this subcommand starts a JVM. It runs
//! `tools/javac-parse-manifest/JavacParseManifest.java` over every Java file
//! of the cache.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{Context, Result};

use super::check::javac::{JavacManifest, Rejection};
use super::check_common::{cache_relative_project_path, collect_files};
use super::download::revision_record;
use super::{UpstreamSource, cache_dir, upstream_sources};

const TOOL: &str = "tools/javac-parse-manifest/JavacParseManifest.java";

pub(crate) fn dump(out: &Path) -> Result<()> {
    let cache = cache_dir("java");
    if !cache.try_exists()? {
        anyhow::bail!(
            "no Java corpus at {}; run `cargo xtask corpus download java` first",
            cache.display()
        );
    }
    let sources = upstream_sources("java")?;
    ensure_cache_at_pins(&cache, &sources)?;
    let mut files = collect_files(&cache, &["java"])?;
    if files.is_empty() {
        anyhow::bail!("no Java files under {}", cache.display());
    }
    files.sort();
    let cache_base = cache.parent().unwrap_or(Path::new("."));
    let java_release = java_release()?;

    let mut listing = String::new();
    for file in &files {
        let absolute = file
            .canonicalize()
            .with_context(|| format!("failed to resolve {}", file.display()))?;
        listing.push_str(&cache_relative_project_path(file, cache_base));
        listing.push('\t');
        listing.push_str(&absolute.to_string_lossy());
        listing.push('\n');
    }

    println!(
        "Parsing {} Java file(s) with javac {java_release} (parse only)...",
        files.len()
    );
    let stdout = run_tool(&listing)?;
    let rejected = parse_rejections(&stdout)?;
    println!(
        "javac rejects {} of {} file(s).",
        rejected.len(),
        files.len()
    );

    let manifest = JavacManifest::new(java_release, files.len(), &sources, rejected);
    let mut json = serde_json::to_string_pretty(&manifest).context("failed to serialize")?;
    json.push('\n');
    std::fs::write(out, json).with_context(|| format!("failed to write {}", out.display()))?;
    println!("Wrote {}", out.display());
    Ok(())
}

/// Fails unless every source of `cache` was extracted at its pinned ref, so a
/// manifest never labels files of another revision, or of a partial download,
/// with the current pins.
fn ensure_cache_at_pins(cache: &Path, sources: &[UpstreamSource]) -> Result<()> {
    for source in sources {
        let record = cache.join(revision_record(source));
        let found = std::fs::read_to_string(&record).ok();
        if found.as_deref().map(str::trim) != Some(source.pin.name()) {
            anyhow::bail!(
                "the Java cache holds {} at {}, not the pinned {}; run \
                 `cargo xtask corpus download java` first",
                source.repo,
                found.as_deref().map_or("no revision", str::trim),
                source.pin.name()
            );
        }
    }
    Ok(())
}

/// The feature release of the `java` on `PATH`.
fn java_release() -> Result<u32> {
    let output = Command::new("java")
        .arg("-XshowSettings:properties")
        .arg("-version")
        .output()
        .context("failed to run `java`; install a JDK (see `cargo xtask corpus toolchains`)")?;
    let text = String::from_utf8_lossy(&output.stderr);
    text.lines()
        .find_map(|line| line.trim().strip_prefix("java.specification.version = "))
        .and_then(|version| version.trim().parse().ok())
        .context("could not read the JDK release from `java -XshowSettings:properties`")
}

fn run_tool(listing: &str) -> Result<String> {
    run_tool_at(Path::new(TOOL), listing)
}

fn run_tool_at(tool: &Path, listing: &str) -> Result<String> {
    let mut child = Command::new("java")
        .arg(tool)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .context("failed to start `java`")?;
    let mut stdin = child.stdin.take().context("no stdin on the javac tool")?;
    // The tool reads all of stdin before it prints, so writing from this
    // thread cannot deadlock against its stdout.
    stdin
        .write_all(listing.as_bytes())
        .context("failed to send the file list to the javac tool")?;
    drop(stdin);
    let output = child
        .wait_with_output()
        .context("failed to wait for the javac tool")?;
    if !output.status.success() {
        anyhow::bail!("the javac tool failed with {}", output.status);
    }
    String::from_utf8(output.stdout).context("the javac tool printed non-UTF-8 output")
}

/// Reads the tool's `path<TAB>position<TAB>key` lines.
fn parse_rejections(stdout: &str) -> Result<Vec<Rejection>> {
    stdout
        .lines()
        .map(|line| {
            let mut fields = line.splitn(3, '\t');
            let (Some(path), Some(position), Some(key)) =
                (fields.next(), fields.next(), fields.next())
            else {
                anyhow::bail!("malformed javac tool line: {line:?}");
            };
            let position = match position {
                "-" => None,
                number => Some(
                    number
                        .parse()
                        .with_context(|| format!("bad position in {line:?}"))?,
                ),
            };
            Ok(Rejection {
                path: path.to_string(),
                position,
                key: key.to_string(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool() -> std::path::PathBuf {
        let root = std::env::var("CARGO_MANIFEST_DIR")
            .unwrap_or_else(|_| env!("CARGO_MANIFEST_DIR").to_owned());
        Path::new(&root).join("../..").join(TOOL)
    }

    /// Runs the real tool over `files` (name, source) and returns its lines.
    fn run_over(files: &[(String, String)]) -> Vec<String> {
        let dir = tempfile::tempdir().unwrap();
        let mut listing = String::new();
        for (name, source) in files {
            let path = dir.path().join(name);
            std::fs::write(&path, source).unwrap();
            listing.push_str(&format!("java/{name}\t{}\n", path.display()));
        }
        let out = run_tool_at(&tool(), &listing)
            .expect("the javac tool needs a JDK on PATH; see `cargo xtask corpus toolchains`");
        out.lines().map(str::to_string).collect()
    }

    #[test]
    fn the_tool_reports_every_rejection_of_a_large_batch() {
        let files: Vec<_> = (0..250)
            .map(|i| (format!("B{i}.java"), format!("class B{i} {{ int x = ; }}")))
            .collect();
        let lines = run_over(&files);
        assert_eq!(
            lines.len(),
            250,
            "javac stops reporting at 100 errors by default"
        );
    }

    #[test]
    fn the_tool_prints_the_earliest_error_as_a_utf8_byte_offset() {
        let files = vec![
            ("Ok.java".to_string(), "class Ok {}".to_string()),
            (
                // Two errors; `é` is two bytes and `€` three, so the byte
                // offset of the first `;` after `= ` differs from its char index.
                "Bad.java".to_string(),
                "class Bad { String s = \"é€\"; int x = ; int y = ; }".to_string(),
            ),
        ];
        let lines = run_over(&files);
        assert_eq!(lines.len(), 1, "{lines:?}");
        let source = &files[1].1;
        let expected = source.find("= ;").unwrap() + 2;
        let fields: Vec<_> = lines[0].split('\t').collect();
        assert_eq!(fields[0], "java/Bad.java");
        assert_eq!(fields[1], expected.to_string());
        assert!(fields[2].starts_with("compiler.err."), "{lines:?}");
    }

    #[test]
    fn a_cache_at_another_revision_is_refused() {
        let cache = tempfile::tempdir().unwrap();
        let sources = upstream_sources("java").unwrap();
        let err = ensure_cache_at_pins(cache.path(), &sources).unwrap_err();
        assert!(err.to_string().contains("no revision"), "{err}");

        for source in &sources {
            std::fs::write(cache.path().join(revision_record(source)), "old\n").unwrap();
        }
        let err = ensure_cache_at_pins(cache.path(), &sources).unwrap_err();
        assert!(err.to_string().contains("not the pinned"), "{err}");

        for source in &sources {
            std::fs::write(
                cache.path().join(revision_record(source)),
                format!("{}\n", source.pin.name()),
            )
            .unwrap();
        }
        ensure_cache_at_pins(cache.path(), &sources).unwrap();
    }

    #[test]
    fn parses_tool_lines() {
        let rejected =
            parse_rejections("java/A.java\t29\tcompiler.err.expected\njava/B.java\t-\tk\n")
                .unwrap();
        assert_eq!(rejected.len(), 2);
        assert_eq!(rejected[0].path, "java/A.java");
        assert_eq!(rejected[0].position, Some(29));
        assert_eq!(rejected[0].key, "compiler.err.expected");
        assert_eq!(rejected[1].position, None);
    }

    #[test]
    fn rejects_malformed_tool_lines() {
        assert!(parse_rejections("java/A.java\t29\n").is_err());
        assert!(parse_rejections("java/A.java\tx\tk\n").is_err());
    }
}
