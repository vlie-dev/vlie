// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use vlie_core::Language;
use vlie_fixtures::{
    KotlinTestSectionKind, split_kotlin_testdata_sections, split_multi_file_fixture,
    strip_kotlin_diagnostic_markers,
};
use walkdir::WalkDir;

use super::check::report::READ_ERROR;

pub(crate) const CACHE_BASE: &str = "tests/.cache";

// ── Corpus model ──────────────────────────────────────────────────────────────

/// A corpus file and all its source units (may be a multi-file bundle).
#[derive(Debug)]
pub struct CorpusProject {
    /// Path relative to `tests/.cache/` with language root prefix, e.g. `kotlin/foo.kt`.
    /// Forward slashes on all platforms.
    pub path: String,
    /// Derived from bundle file extension (METADATA ONLY — never dispatch on this field).
    pub language: Language,
    pub units: Vec<SourceUnit>,
    /// Set when the whole project is skipped from all checks.
    pub skipped_reason: Option<String>,
}

impl CorpusProject {
    /// The unit holding the whole text of a standalone `.java` file, which is
    /// the text `javac` parses, or `None` for a bundle that was split into
    /// sections.
    pub(crate) fn whole_java_file(&self) -> Option<&SourceUnit> {
        let [unit] = self.units.as_slice() else {
            return None;
        };
        let file_name = self.path.rsplit('/').next();
        (self.language == Language::Java
            && unit.language == Language::Java
            && file_name == Some(unit.name.as_str()))
        .then_some(unit)
    }
}

/// One parse unit within a corpus project.
#[derive(Debug)]
pub struct SourceUnit {
    pub name: String,
    pub source: String,
    pub language: Language,
}

fn strip_cur_dir(path: &Path) -> &Path {
    let mut current = path;
    while let Ok(rest) = current.strip_prefix(".") {
        if rest.as_os_str().is_empty() {
            break;
        }
        current = rest;
    }
    current
}

pub(crate) fn cache_relative_project_path(path: &Path, cache_base: &Path) -> String {
    if let Ok(rel) = path.strip_prefix(cache_base)
        && !rel.is_absolute()
    {
        return rel.to_string_lossy().replace('\\', "/");
    }
    if let (Ok(canon_path), Ok(canon_base)) = (path.canonicalize(), cache_base.canonicalize())
        && let Ok(rel) = canon_path.strip_prefix(&canon_base)
    {
        return rel.to_string_lossy().replace('\\', "/");
    }
    let trimmed = strip_cur_dir(path);
    if let Ok(rel) = trimmed.strip_prefix(CACHE_BASE) {
        return rel.to_string_lossy().replace('\\', "/");
    }
    trimmed.to_string_lossy().replace('\\', "/")
}

// ── Bundle section keys ───────────────────────────────────────────────────────
//
// Prefix each bundle section key with its 1-based position among the sections
// returned by the splitter, including skipped sections. This keeps repeated
// names distinct in HIR lookup and reports. The rest of the key is readable:
// - Unqualified file `<file>`: `<n>/files/<clean_path>`
// - Module body `// MODULE: <mod>`: `<n>/modules/<mod_seg>/module`
// - Module-qualified file `<file>`: `<n>/modules/<mod_seg>/files/<clean_path>`

fn encode_section_segment(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '%' => out.push_str("%25"),
            '/' => out.push_str("%2F"),
            '\\' => out.push_str("%5C"),
            ':' => out.push_str("%3A"),
            other => out.push(other),
        }
    }
    match out.as_str() {
        "" => "_empty_".to_string(),
        "." => "%2E".to_string(),
        ".." => "%2E%2E".to_string(),
        _ => out,
    }
}

fn encode_section_rel_path(raw: &str) -> String {
    let normalized = raw.trim().replace('\\', "/");
    let parts: Vec<String> = normalized
        .split('/')
        .filter(|s| !s.is_empty())
        .map(encode_section_segment)
        .collect();
    if parts.is_empty() {
        return "_empty_".to_string();
    }
    parts.join("/")
}

fn module_section_key(ordinal: usize, raw_module: &str) -> String {
    format!(
        "{ordinal}/modules/{}/module",
        encode_section_segment(raw_module.trim())
    )
}

fn file_section_key(ordinal: usize, module: Option<&str>, raw_file: &str) -> String {
    let file_rel = encode_section_rel_path(raw_file);
    match module {
        Some(module) => format!(
            "{ordinal}/modules/{}/files/{file_rel}",
            encode_section_segment(module.trim())
        ),
        None => format!("{ordinal}/files/{file_rel}"),
    }
}

fn normalize_unit_source(language: Language, raw_source: String) -> String {
    match language {
        Language::Kotlin => strip_kotlin_diagnostic_markers(&raw_source),
        _ => raw_source,
    }
}

// A named fixture section is a source only when its name says `.java` or `.kt`;
// any other named file, such as `README` or `lombok.config`, is a project file
// (`FixtureFile::is_project_file`). An unnamed single file takes the container's
// language.
fn classify_fixture_unit_language(name: Option<&str>, default_lang: Language) -> Option<Language> {
    let Some(name) = name else {
        return Some(default_lang);
    };
    let trimmed = name.trim();
    if trimmed.ends_with(".java") {
        Some(Language::Java)
    } else if trimmed.ends_with(".kt") {
        Some(Language::Kotlin)
    } else {
        None
    }
}

fn classify_testdata_file_language(raw_name: &str, bundle_lang: Language) -> Option<Language> {
    let trimmed = raw_name.trim();
    if trimmed.ends_with(".kts") {
        return None;
    }
    if trimmed.ends_with(".java") {
        return Some(Language::Java);
    }
    if trimmed.ends_with(".kt") {
        return Some(Language::Kotlin);
    }
    let file_name = trimmed.rsplit(['/', '\\']).next().unwrap_or(trimmed);
    if bundle_lang == Language::Java && !file_name.contains('.') {
        Some(Language::Java)
    } else {
        None
    }
}

/// Build a `CorpusProject` from a corpus file on disk.
///
/// `cache_base` is `tests/.cache/` (without trailing language component).
/// The project path stored in the result is the file path relative to
/// `cache_base`, normalized to forward slashes.
pub fn extract_project(path: &Path, cache_base: &Path) -> CorpusProject {
    let project_path = cache_relative_project_path(path, cache_base);
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    let bundle_language = Language::from_extension(ext);

    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(err) => {
            return CorpusProject {
                path: project_path,
                language: bundle_language,
                units: Vec::new(),
                skipped_reason: Some(format!("{READ_ERROR} {err}")),
            };
        }
    };
    // Decode non-UTF-8 test fixtures (such as OpenJDK's encoding tests) with
    // U+FFFD replacement, matching `vlie-vfs`, while preserving real I/O read
    // errors above.
    let raw = String::from_utf8(bytes)
        .unwrap_or_else(|err| String::from_utf8_lossy(err.as_bytes()).into_owned());

    match bundle_language {
        Language::Java | Language::Kotlin => {
            extract_source_project(path, project_path, bundle_language, &raw)
        }
        _ => CorpusProject {
            path: project_path,
            language: bundle_language,
            units: Vec::new(),
            skipped_reason: Some(format!("unsupported file extension: {ext}")),
        },
    }
}

fn extract_source_project(
    path: &Path,
    project_path: String,
    bundle_language: Language,
    raw: &str,
) -> CorpusProject {
    // 1. Vlie `// ===== file: <name> =====` multi-file fixtures.
    let fixture_files = split_multi_file_fixture(raw, bundle_language);
    if fixture_files.iter().any(|f| f.name.is_some()) {
        let mut units = Vec::new();
        for (index, f) in fixture_files.into_iter().enumerate() {
            let Some(language) = classify_fixture_unit_language(f.name.as_deref(), bundle_language)
            else {
                continue;
            };
            let name = file_section_key(
                index + 1,
                f.module_id.as_deref(),
                f.name.as_deref().unwrap_or("file"),
            );
            let source = normalize_unit_source(language, f.content);
            units.push(SourceUnit {
                name,
                source,
                language,
            });
        }
        if units.is_empty() {
            return CorpusProject {
                path: project_path,
                language: bundle_language,
                units: Vec::new(),
                skipped_reason: Some("kts-only-bundle".to_string()),
            };
        }
        return CorpusProject {
            path: project_path,
            language: bundle_language,
            units,
            skipped_reason: None,
        };
    }

    // 2. Kotlin compiler testData `// FILE:` / `// MODULE:` multi-section bundles.
    let sections = split_kotlin_testdata_sections(raw);
    if !sections.is_empty() {
        let mut current_module: Option<String> = None;
        let mut units = Vec::new();
        let mut has_kotlin = false;
        for (index, section) in sections.into_iter().enumerate() {
            let ordinal = index + 1;
            match section.kind {
                KotlinTestSectionKind::Module => {
                    if bundle_language == Language::Kotlin {
                        has_kotlin = true;
                    }
                    units.push(SourceUnit {
                        name: module_section_key(ordinal, &section.name),
                        source: normalize_unit_source(bundle_language, section.body),
                        language: bundle_language,
                    });
                    current_module = Some(section.name);
                }
                KotlinTestSectionKind::File => {
                    let Some(language) =
                        classify_testdata_file_language(&section.name, bundle_language)
                    else {
                        continue;
                    };
                    if language == Language::Kotlin {
                        has_kotlin = true;
                    }
                    units.push(SourceUnit {
                        name: file_section_key(ordinal, current_module.as_deref(), &section.name),
                        source: normalize_unit_source(language, section.body),
                        language,
                    });
                }
            }
        }
        if units.is_empty() {
            return CorpusProject {
                path: project_path,
                language: bundle_language,
                units: Vec::new(),
                skipped_reason: Some("kts-only-bundle".to_string()),
            };
        }
        if bundle_language == Language::Kotlin && !has_kotlin {
            return CorpusProject {
                path: project_path,
                language: bundle_language,
                units: Vec::new(),
                skipped_reason: Some("all-java-bundle".to_string()),
            };
        }
        return CorpusProject {
            path: project_path,
            language: bundle_language,
            units,
            skipped_reason: None,
        };
    }

    // 3. Standalone single-file unit.
    let name = match bundle_language {
        Language::Kotlin => "file".to_string(),
        _ => path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("file")
            .to_string(),
    };
    CorpusProject {
        path: project_path,
        language: bundle_language,
        units: vec![SourceUnit {
            name,
            source: normalize_unit_source(bundle_language, raw.to_string()),
            language: bundle_language,
        }],
        skipped_reason: None,
    }
}

/// Resolve the scan directory.
///
/// `cache_base` is `tests/.cache/`. `subpath` may be:
/// - `None` → scan all of `cache_base`.
/// - A relative path that includes the language root prefix, e.g. `kotlin/compiler/testData`.
///   Resolved under `cache_base`.
/// - An absolute path — used as-is.
pub(crate) fn resolve_scan_dir(cache_base: &Path, subpath: Option<&Path>) -> PathBuf {
    match subpath {
        Some(p) if p.is_absolute() => p.to_path_buf(),
        Some(p) => {
            let p = strip_cur_dir(p);
            let rel = p
                .strip_prefix(cache_base)
                .or_else(|_| p.strip_prefix(CACHE_BASE))
                .unwrap_or(p);
            cache_base.join(rel)
        }
        None => cache_base.to_path_buf(),
    }
}

pub fn collect_files(dir: &Path, extensions: &[&str]) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for entry in WalkDir::new(dir) {
        let entry = entry.with_context(|| format!("failed to scan {}", dir.display()))?;
        let path = entry.path();
        if path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| extensions.contains(&ext))
            && path
                .metadata()
                .with_context(|| format!("failed to read {}", path.display()))?
                .is_file()
        {
            files.push(entry.into_path());
        }
    }
    Ok(files)
}
