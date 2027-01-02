// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The checks of a compilation's source and target level, and how its
//! options and the project model state them.

use smol_str::SmolStr;
use vlie_diagnostics::DiagnosticKind;
use vlie_salsa::{CheckedFiles, Db, JavacOptions};

use super::CompilationDiagnostic;
use super::options::Levels;

/// The warnings javac's `Arguments.validate` gives a compilation's source
/// and target level in its `options` lint, which is on unless turned off:
/// the oldest level it accepts, 8 in javac 25, is obsolete, a source level
/// of 8 or older without `--release` or a boot class path compiles against
/// the running JDK's classes, and a source level from 9 below javac's own
/// without `--release` or `--system` compiles against the running JDK's
/// modules. The project model's level supplies the source and, unless
/// overridden by `-target`, the target.
pub(super) fn diagnose_level(
    db: &dyn Db,
    module: &Option<SmolStr>,
    files: CheckedFiles<'_>,
    javac: &JavacOptions,
    versions: Option<&vlie_core::TargetVersions>,
    out: &mut Vec<CompilationDiagnostic>,
) {
    let Some(versions) = versions else {
        return;
    };
    let level = SmolStr::new(versions.java.0.to_string());
    let kinds = [
        DiagnosticKind::SourceLevelWithoutBootClassPath,
        DiagnosticKind::SourceLevelWithoutSystemModules,
        DiagnosticKind::ObsoleteSourceLevel,
        DiagnosticKind::ObsoleteTargetLevel,
        DiagnosticKind::ObsoleteLevelSuppression,
    ];
    let levels = Levels::of(db, &kinds, files, javac, versions);
    levels.record_checks();
    let mut push = |kind: DiagnosticKind, args: Vec<SmolStr>| {
        out.extend(levels.finding(module, kind, args));
    };
    if versions.java <= OBSOLETE_LEVEL && !versions.java_release && javac.boot_class_path.is_none()
    {
        push(
            DiagnosticKind::SourceLevelWithoutBootClassPath,
            vec![level.clone()],
        );
    }
    if versions.java > OBSOLETE_LEVEL
        && versions.java < versions.java_compiler
        && !versions.java_release
        && javac.system.is_none()
    {
        push(
            DiagnosticKind::SourceLevelWithoutSystemModules,
            vec![level.clone()],
        );
    }
    let obsolete_source = versions.java == OBSOLETE_LEVEL;
    let obsolete_target = javac.target.as_deref().map_or(obsolete_source, |target| {
        level_number(target) == Some(u32::from(OBSOLETE_LEVEL.0))
    });
    if obsolete_source {
        push(DiagnosticKind::ObsoleteSourceLevel, vec![level]);
    }
    if obsolete_target {
        push(
            DiagnosticKind::ObsoleteTargetLevel,
            vec![SmolStr::new(OBSOLETE_LEVEL.0.to_string())],
        );
    }
    if obsolete_source || obsolete_target {
        push(DiagnosticKind::ObsoleteLevelSuppression, Vec::new());
    }
}

/// javac 25's `Source.MIN` and `Target.MIN`, the oldest level it compiles.
pub(super) const OBSOLETE_LEVEL: vlie_core::JavaVersion = vlie_core::JavaVersion(8);

/// The source level and the `-target` that `Arguments.validate` rejects
/// together (`source.target.conflict`): a `-target` below the source's
/// `requiredTarget`, the source level itself from 8 on. The source is
/// `-source`, else the model's level, which the build passes as `-source`.
/// A `--release` level excludes `-target`, which another check reports.
/// With no source level known, javac's default source decides
/// (`target.default.source.conflict`), but a build that passes `-target`
/// passes its `-source` too, which the model may not hold, so there is no
/// answer then.
pub(super) fn source_target_conflict(
    javac: &JavacOptions,
    versions: Option<&vlie_core::TargetVersions>,
) -> Option<(SmolStr, SmolStr)> {
    if versions.is_some_and(|v| v.java_release) {
        return None;
    }
    let target = javac.target.as_ref()?;
    let t = level_number(target)?;
    let (written, s) = match &javac.source {
        Some(source) => (source.clone(), level_number(source)?),
        None => {
            let java = versions?.java.0;
            (SmolStr::new(java.to_string()), u32::from(java))
        }
    };
    (s >= 8 && t < s).then(|| (written, target.clone()))
}

/// A numeric source or target option, accepting javac's `1.N` spelling.
pub(super) fn level_number(value: &str) -> Option<u32> {
    value
        .strip_prefix("1.")
        .unwrap_or(value)
        .parse::<u32>()
        .ok()
}

/// The source level javac compiles at: `-source`, else the level the model
/// gives the compilation, which the build passes as `-source` or
/// `--release`.
pub(super) fn source_level(
    javac: &JavacOptions,
    versions: Option<&vlie_core::TargetVersions>,
) -> Option<u32> {
    javac
        .source
        .as_deref()
        .and_then(level_number)
        .or_else(|| versions.map(|v| u32::from(v.java.0)))
}
