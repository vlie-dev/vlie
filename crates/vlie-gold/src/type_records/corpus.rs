// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! An explicit corpus comparison report for inspecting the exact
//! differences of newly captured compiler records. Each fixture is isolated
//! so that a panic, malformed capture or missing sidecar is reported alongside
//! the other results. An optional header migration preserves existing gold
//! output while bringing its source header up to date.

use std::collections::BTreeSet;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{Value, json};
use vlie_common::inferred_types::compare_types;
use vlie_common::{FixtureHeaderSplit, fixture_header_line};

use crate::annotations::split_edits;
use crate::decode_fixture;
use crate::layer::{collect_fixtures, fixture_language};

use super::*;

fn is_types_layer(path: &Path) -> bool {
    path.components()
        .any(|component| component.as_os_str() == "types")
        && path
            .components()
            .any(|component| component.as_os_str() == "layers")
}

/// Refresh the source header of an existing gold when a verdict is renewed.
/// The recorder preserves existing header line counts; unrelated expectation
/// lines, source bytes and semantic gold output must be identical. A type-layer
/// fixture's own byte offsets may move with the changed verdict line length.
fn renew_gold_header(path: &Path, source: &str, writer: &GoldWriter) -> Result<bool, String> {
    let types_layer = is_types_layer(path);
    let gold_path = sidecar(path, if types_layer { ".types.gold" } else { ".gold" });
    let gold = std::fs::read_to_string(&gold_path).map_err(|error| error.to_string())?;
    let old = gold
        .strip_prefix("## Source\n")
        .ok_or_else(|| "gold has no Source section".to_owned())?;
    let new_header = FixtureHeaderSplit::parse(source.as_bytes());
    let old_header = FixtureHeaderSplit::parse(old.as_bytes());
    let new_head_len = source.len() - new_header.body.len();
    let old_head_len = old.len() - old_header.body.len();
    let new_body = &source[new_head_len..];
    let old_body_and_gold = &old[old_head_len..];
    // The existing Source section must contain exactly the same program.
    let suffix = old_body_and_gold
        .strip_prefix(new_body)
        .ok_or_else(|| "gold Source body changed".to_owned())?;
    let suffix = if source.ends_with('\n') {
        suffix
    } else {
        suffix
            .strip_prefix('\n')
            .ok_or_else(|| "gold Source newline changed".to_owned())?
    };
    if !suffix.is_empty() && !suffix.starts_with("\n## ") {
        return Err("gold Source body or section boundary changed".into());
    }
    if old_header.lines.len() != new_header.lines.len() {
        return Err(
            "gold header line count changed, verify positional migration separately".into(),
        );
    }
    let unaffected = |split: &FixtureHeaderSplit<'_>| {
        split
            .lines
            .iter()
            .filter_map(|(line, _)| line.as_deref())
            .filter(|line| fixture_header_line(line).is_none_or(|(key, _)| key != "verdict"))
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    if unaffected(&old_header) != unaffected(&new_header) {
        return Err("gold header changed outside the compiler verdict".into());
    }
    if old[..old_head_len] == source[..new_head_len] {
        return Ok(false);
    }
    let mut updated = writer.source_section();
    let primary = writer.files().last().expect("primary fixture file");
    // Inference gold positions index the primary file, which includes the
    // fixture header only for the unmarked single-file form.
    if types_layer
        && primary.name.is_none()
        && primary.content == source
        && old_head_len != new_head_len
    {
        updated.push_str(&shift_inference_ranges(suffix, old_head_len, new_head_len)?);
    } else {
        updated.push_str(suffix);
    }
    std::fs::write(&gold_path, updated).map_err(|error| error.to_string())?;
    Ok(true)
}

fn shift_inference_ranges(
    gold: &str,
    old_header: usize,
    new_header: usize,
) -> Result<String, String> {
    let mut shifted = String::new();
    for line in gold.split_inclusive('\n') {
        let Some(row) = line.strip_prefix("  ") else {
            shifted.push_str(line);
            continue;
        };
        let Some(range_text) = row.split_whitespace().next() else {
            shifted.push_str(line);
            continue;
        };
        let Some((start, end)) = range_text.split_once("..") else {
            shifted.push_str(line);
            continue;
        };
        let (start, end) = (
            start
                .parse::<usize>()
                .map_err(|_| "invalid inference gold range")?,
            end.parse::<usize>()
                .map_err(|_| "invalid inference gold range")?,
        );
        if start < old_header || end < start {
            return Err("inference gold range overlaps the changed fixture header".into());
        }
        let rest = row
            .get(range_text.len().max(10) + 2..)
            .ok_or_else(|| "malformed inference gold row".to_owned())?;
        if !rest.starts_with('"') && !rest.starts_with("<?>") {
            return Err("malformed inference gold snippet".into());
        }
        let range = format!(
            "{}..{}",
            start - old_header + new_header,
            end - old_header + new_header
        );
        shifted.push_str(&format!("  {range:<10}  {rest}"));
    }
    Ok(shifted)
}

fn fixtures() -> Vec<PathBuf> {
    let root = workspace_root();
    if let Some(manifest) = std::env::var_os("VLIE_TYPES_MANIFEST") {
        let manifest = std::fs::read_to_string(manifest).expect("read type comparison manifest");
        return manifest
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| root.join(line.trim()))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
    }
    let mut fixtures = collect_fixtures(&root.join("tests/layers/types"));
    fixtures.extend(
        collect_fixtures(&root.join("tests/diagnostics"))
            .into_iter()
            .filter(|path| {
                let bytes = std::fs::read(path).expect("read diagnostic fixture header");
                FixtureHeaderSplit::parse(&bytes)
                    .lines
                    .iter()
                    .any(|(line, _)| {
                        line.as_deref()
                            .and_then(fixture_header_line)
                            .is_some_and(|(key, value)| {
                                key == "verdict" || (key == "types" && value == "recorded")
                            })
                    })
                    || sidecar(path, TYPE_SIDECAR_SUFFIX).is_file()
            }),
    );
    fixtures.sort();
    fixtures
}

fn compare_fixture(path: &Path, strict: bool) -> Result<Value, String> {
    let whole = std::fs::read(path).map_err(|error| error.to_string())?;
    let decoded = decode_fixture(&whole);
    let (source, edits) = split_edits(&decoded.text)?;
    let language = fixture_language(path).ok_or_else(|| "fixture has no language".to_owned())?;
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| "fixture name is not UTF-8".to_owned())?;
    let mut writer =
        GoldWriter::try_new(source, name, language).map_err(|error| error.to_string())?;
    if let Some(undecodable) = decoded.undecodable {
        if !edits.is_empty() {
            return Err("a fixture with undecodable bytes cannot state an edit".into());
        }
        writer.set_undecodable(undecodable)?;
    }
    let snapshot = read_snapshot(path, &whole, &compiler_versions(&writer, reference_pins()))?;
    let actual = collect(&writer);
    let comparison = compare_types(&snapshot.records, &actual);
    let agreement_errors = if strict {
        snapshot.disagreements(&actual)
    } else {
        Vec::new()
    };
    let gold_header_updated = if std::env::var_os("VLIE_TYPES_UPDATE_GOLD_HEADER").is_some() {
        match renew_gold_header(path, source, &writer) {
            Ok(updated) => json!(updated),
            Err(error) => json!({"error": error}),
        }
    } else {
        Value::Null
    };
    Ok(json!({
        "source_hash": snapshot.source_hash,
        "compilers": snapshot.compilers,
        "capture_notes": snapshot.capture_notes,
        "compiler_observations": snapshot.records.len(),
        "vlie_observations": actual.len(),
        "known_differences": snapshot.known_differences,
        "comparison": comparison,
        "agreement_errors": agreement_errors,
        "gold_header_updated": gold_header_updated,
    }))
}

/// Report all required fixtures or an explicit completed-capture manifest.
/// The report contains one JSON object per fixture, with actual structural
/// differences and any capture/analysis error. The fixture trials enforce
/// agreement independently of this investigation tool.
/// With `VLIE_TYPES_STRICT=1`, a capture error or disagreement with the
/// exact tracked difference set also fails the report trial.
#[test]
#[ignore = "explicit compiler type comparison report"]
fn type_records_full_comparison() {
    let paths = fixtures();
    assert!(
        !paths.is_empty(),
        "type comparison manifest holds no fixtures"
    );
    let report = std::env::var_os("VLIE_TYPES_REPORT")
        .expect("set VLIE_TYPES_REPORT to a JSONL output path");
    let output = Mutex::new(BufWriter::new(
        File::create(report).expect("create comparison report"),
    ));
    let cursor = AtomicUsize::new(0);
    let errors = AtomicUsize::new(0);
    let disagreements = AtomicUsize::new(0);
    let strict = std::env::var("VLIE_TYPES_STRICT").as_deref() == Ok("1");
    let jobs = std::env::var("VLIE_TYPES_JOBS")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .filter(|&value| value != 0)
        .unwrap_or_else(|| std::thread::available_parallelism().map_or(1, |n| n.get().min(4)));
    std::thread::scope(|scope| {
        for _ in 0..jobs.min(paths.len()) {
            scope.spawn(|| {
                loop {
                    let index = cursor.fetch_add(1, Ordering::Relaxed);
                    let Some(path) = paths.get(index) else {
                        break;
                    };
                    let result = std::panic::catch_unwind(|| compare_fixture(path, strict));
                    let mut row = match result {
                        Ok(Ok(row)) => {
                            if let Some(problems) = row["agreement_errors"].as_array() {
                                disagreements.fetch_add(problems.len(), Ordering::Relaxed);
                            }
                            row
                        }
                        Ok(Err(error)) => {
                            errors.fetch_add(1, Ordering::Relaxed);
                            json!({"error": error})
                        }
                        Err(panic) => {
                            errors.fetch_add(1, Ordering::Relaxed);
                            let error = panic
                                .downcast_ref::<String>()
                                .map(String::as_str)
                                .or_else(|| panic.downcast_ref::<&str>().copied())
                                .unwrap_or("analysis panicked");
                            json!({"error": error})
                        }
                    };
                    row["fixture"] = json!(
                        path.strip_prefix(workspace_root())
                            .unwrap_or(path)
                            .display()
                            .to_string()
                    );
                    let mut output = output.lock().expect("comparison report output lock");
                    serde_json::to_writer(&mut *output, &row).expect("write comparison result");
                    output.write_all(b"\n").expect("finish comparison result");
                    output.flush().expect("flush comparison result");
                }
            });
        }
    });
    let errors = errors.load(Ordering::Relaxed);
    let disagreements = disagreements.load(Ordering::Relaxed);
    eprintln!(
        "Compared {} fixtures; {errors} capture or analysis errors; {disagreements} disagreements with recorded types",
        paths.len()
    );
    if strict {
        assert_eq!(
            (errors, disagreements),
            (0, 0),
            "strict type comparison failed; inspect VLIE_TYPES_REPORT"
        );
    }
}

#[test]
fn type_records_renew_gold_header_preserves_diagnostics() {
    let temp = tempfile::tempdir().expect("temporary fixture directory");
    let path = temp.path().join("Types.java");
    let old = "//! verdict: javac 27.0.1.1 accept h=old\nclass Types {}\n";
    let new = "//! verdict: javac 27.0.1.1 accept h=new\nclass Types {}\n";
    let diagnostics = "\n## Diagnostics\n  (count: 1)\nJ00000 Sample 2:1..2:6  \"class\"\n";
    let gold = sidecar(&path, ".gold");
    std::fs::write(&gold, format!("## Source\n{old}{diagnostics}")).unwrap();
    let writer = GoldWriter::new(new, "Types.java", Language::Java);
    assert!(renew_gold_header(&path, new, &writer).unwrap());
    assert_eq!(
        std::fs::read_to_string(&gold).unwrap(),
        format!("## Source\n{new}{diagnostics}")
    );
    let edited = new.replace("class Types", "class Edited");
    let writer = GoldWriter::new(&edited, "Types.java", Language::Java);
    assert!(renew_gold_header(&path, &edited, &writer).is_err());
    assert_eq!(
        std::fs::read_to_string(&gold).unwrap(),
        format!("## Source\n{new}{diagnostics}")
    );
}

#[test]
fn type_records_renew_gold_header_shifts_only_inference_offsets() {
    let old = "\n## Inference: func\n  30..32      \" 1\"                  Literal             Int\n  <no range>  <?>                   Missing             Error\n";
    let new = old.replace("30..32", "34..36");
    assert_eq!(shift_inference_ranges(old, 20, 24).unwrap(), new);
    assert!(shift_inference_ranges(old, 31, 35).is_err());
}
