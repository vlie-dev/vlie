// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! When a fixture may mark build modules as test compilations with
//! `test-modules:`: only when the harness and `cargo xtask verdict` both give
//! each of its build modules a compilation of its own.

use vlie_fixtures::{FixtureFile, build_modules};

use crate::header::FixtureHeader;

/// Reports why the fixture's `test-modules:` can't mark its compilations: it
/// names a build module no file is of, the header or a patch archive makes
/// the whole fixture one compilation, or the `// MODULE:` lines don't state
/// the complete build-module graph the verdict compiles by.
pub(crate) fn check(
    header: &FixtureHeader,
    files: &[FixtureFile],
    has_patch_archives: bool,
) -> Result<(), String> {
    if header.test_modules.is_empty() {
        return Ok(());
    }
    for module in &header.test_modules {
        if !files.iter().any(|f| f.module_id.as_deref() == Some(module)) {
            return Err(format!(
                "`test-modules:` names {module:?}, which no file is of"
            ));
        }
    }
    if header.no_module_source_path {
        return Err(
            "`test-modules:` needs a compilation per build module, and `module-source-path: \
             none` compiles the fixture as one"
                .to_string(),
        );
    }
    if has_patch_archives {
        return Err(
            "`test-modules:` needs a compilation per build module, and a `patcharchive/` file \
             compiles the fixture as one"
                .to_string(),
        );
    }
    if build_modules(files).is_none() {
        return Err(
            "`test-modules:` needs the complete build-module graph: a `// MODULE: :id -> :dep` \
             line on every file, naming only the fixture's build modules and with no cycle"
                .to_string(),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use smol_str::SmolStr;
    use vlie_core::Language;
    use vlie_fixtures::split_multi_file_fixture;

    use super::*;
    use crate::GoldWriter;

    const MAIN: &str = "// ===== file: a/module-info.java =====\n// MODULE: :a ->\nmodule a {}\n";
    const TEST: &str =
        "// ===== file: checks/a/module-info.java =====\n// MODULE: :t -> :a\nmodule a {}\n";

    fn load(source: &str) -> Result<GoldWriter, String> {
        GoldWriter::try_new(source, "module-info.java", Language::Java).map_err(|e| e.message)
    }

    #[test]
    fn a_complete_graph_marks_the_named_compilation_alone() {
        let gold = load(&format!("//! test-modules: :t\n{MAIN}{TEST}")).unwrap();
        let db = gold.db.db();
        let compilations = vlie_salsa::Db::file_compilations(db).unwrap();
        let marked: Vec<bool> = gold
            .file_ids
            .iter()
            .map(|&file| vlie_salsa::is_test_source(db, file))
            .collect();
        assert_eq!(marked, [false, true]);
        let names: Vec<SmolStr> = compilations
            .compilations(db)
            .keys()
            .map(|id| id.module.clone())
            .collect();
        assert_eq!(names, [":a", ":t"]);

        // The module-import regression has both a descriptor and an
        // ordinary source file in its marked compilation.
        let gold = load(include_str!(
            "../../../diagnostics/java/06-resolution/UnresolvedTypeRef_module_import_of_own_test_descriptor_negative.java"
        ))
        .unwrap();
        let marked: Vec<bool> = gold
            .file_ids
            .iter()
            .map(|&file| vlie_salsa::is_test_source(gold.db.db(), file))
            .collect();
        assert_eq!(marked, [false, false, false, true, true]);
    }

    /// The harness rejects each fixture the verdict would compile otherwise
    /// than the marking says.
    #[test]
    fn a_marking_the_verdict_would_not_compile_is_rejected() {
        for (source, reason) in [
            (
                format!("//! test-modules: :u\n{MAIN}{TEST}"),
                "no file is of",
            ),
            (
                format!("//! test-modules: :t\n//! module-source-path: none\n{MAIN}{TEST}"),
                "`module-source-path: none`",
            ),
            (
                format!("//! test-modules: :t\n{}{TEST}", MAIN.replace(" ->", "")),
                "complete build-module graph",
            ),
            (
                format!("//! test-modules: :t\n{MAIN}{}", TEST.replace(":a", ":c")),
                "\":c\", which no file belongs to",
            ),
            (
                format!(
                    "//! test-modules: :t\n{}{TEST}",
                    MAIN.replace(" ->", " -> :t")
                ),
                "complete build-module graph",
            ),
        ] {
            let message = load(&source).err().unwrap_or_default();
            assert!(message.contains(reason), "input: {source}\ngot: {message}");
        }
        let source = format!("//! test-modules: :t\n{MAIN}{TEST}");
        let header = FixtureHeader::parse(&source).unwrap();
        let files = split_multi_file_fixture(&source, Language::Java);
        assert_eq!(check(&header, &files, false), Ok(()));
        let message = check(&header, &files, true).unwrap_err();
        assert!(message.contains("`patcharchive/`"), "{message}");
    }
}
