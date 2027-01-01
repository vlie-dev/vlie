// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Syntax analysis facade re-exporting the shared framework and built-in Java
//! and Kotlin syntax checks.

use vlie_core::Language;

pub use vlie_syntax::analysis::*;
pub use vlie_syntax_check_java as java;
pub use vlie_syntax_check_kotlin as kotlin;

/// Return the built-in check set for `language`.
pub fn builtin_syntax_checks(language: Language) -> &'static [Box<dyn SyntaxCheck>] {
    match language {
        Language::Java => java::all_checks(),
        Language::Kotlin | Language::KotlinScript => kotlin::all_checks(),
        _ => &[],
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use parking_lot::Mutex;
    use proptest::prelude::*;
    use proptest::test_runner::RngSeed;
    use vlie_core::{JavaVersion, KotlinVersion};

    use vlie_core::{FileId, TargetVersions};
    use vlie_diagnostics::{Diagnostic, DiagnosticKind};
    use vlie_syntax_kind::SyntaxKind;
    use crate::SyntaxNode;
    use super::*;
    use crate::{AstNode, ParseMode, parse_java, parse_kotlin, parse_kotlin_script};

    const JAVA_SOURCE: &str = "class C { abstract native void f() {} void g() { break; continue; while (true) { Runnable r = () -> { break; }; } } }";
    const KOTLIN_SOURCE: &str = "class C { const val x = 1; abstract fun f() {} fun g() { break; continue; while (true) { fun nested() { break } } } }";

    fn root(source: &str, language: Language, mode: ParseMode) -> SyntaxNode {
        match language {
            Language::Java => parse_java(source, mode).tree().syntax().clone(),
            Language::Kotlin => parse_kotlin(source, mode).tree().syntax().clone(),
            Language::KotlinScript => parse_kotlin_script(source, mode).tree().syntax().clone(),
            _ => unreachable!("fixture language"),
        }
    }

    fn validate(
        root: &SyntaxNode,
        language: Language,
        checks: &[Box<dyn SyntaxCheck>],
        versions: TargetVersions,
    ) -> Vec<Diagnostic> {
        run_checks(
            root,
            &ParentMap::build(root),
            FileId::new(0),
            language,
            checks,
            versions,
        )
    }

    fn fixtures() -> [(Language, &'static [&'static str]); 2] {
        [
            (
                Language::Java,
                &[
                    JAVA_SOURCE,
                    include_str!(
                        "../../../../tests/diagnostics/java/02-modifiers-and-declaration/ConflictingModifiers.java"
                    ),
                    include_str!(
                        "../../../../tests/diagnostics/java/19-control-flow-jumps/BreakOutsideSwitchOrLoop.java"
                    ),
                    include_str!(
                        "../../../../tests/diagnostics/java/27-version-gates/FeatureBelowMinVersion.java"
                    ),
                ],
            ),
            (
                Language::Kotlin,
                &[
                    KOTLIN_SOURCE,
                    include_str!(
                        "../../../../tests/diagnostics/kotlin/02-modifiers-and-declaration/MixedModifierErrorsReportOncePerModifier.kt"
                    ),
                    include_str!(
                        "../../../../tests/diagnostics/kotlin/19-control-flow-jumps/NonLocalBreakInNonInlineLambda_local_function.kt"
                    ),
                    include_str!(
                        "../../../../tests/diagnostics/kotlin/14-class-kind-semantics/AnnotationClassMember_function.kt"
                    ),
                ],
            ),
        ]
    }

    fn versions() -> [TargetVersions; 2] {
        [
            TargetVersions::default(),
            TargetVersions {
                java: JavaVersion::MIN,
                kotlin: KotlinVersion::V2_0,
                ..TargetVersions::default()
            },
        ]
    }

    // Attribute emissions to the actual check, even when two checks declare
    // the same diagnostic code. Delegate with the same shared walk context.
    struct RecordingCheck {
        check: &'static dyn SyntaxCheck,
        diagnostics: Arc<Mutex<Vec<Diagnostic>>>,
    }

    impl SyntaxCheck for RecordingCheck {
        fn name(&self) -> &'static str {
            self.check.name()
        }
        fn languages(&self) -> &'static [Language] {
            self.check.languages()
        }
        fn interested_kinds(&self) -> &'static [SyntaxKind] {
            self.check.interested_kinds()
        }
        fn codes(&self) -> &'static [DiagnosticKind] {
            self.check.codes()
        }

        fn visit(
            &self,
            node: &SyntaxNode,
            parent_map: &ParentMap,
            file: FileId,
            language: Language,
            out: &mut Vec<Diagnostic>,
        ) {
            let before = out.len();
            self.check.visit(node, parent_map, file, language, out);
            self.diagnostics.lock().extend_from_slice(&out[before..]);
        }

        fn visit_with_context(
            &self,
            node: &SyntaxNode,
            parent_map: &ParentMap,
            context: &SyntaxContext,
            file: FileId,
            language: Language,
            out: &mut Vec<Diagnostic>,
        ) {
            let before = out.len();
            self.check
                .visit_with_context(node, parent_map, context, file, language, out);
            self.diagnostics.lock().extend_from_slice(&out[before..]);
        }
    }

    #[test]
    fn syntax_validator_checks_are_independent() {
        for (language, sources) in fixtures() {
            let checks = builtin_syntax_checks(language);
            for source in sources {
                let root = root(source, language, ParseMode::Full);
                for versions in versions() {
                    let recordings: Vec<_> = checks
                        .iter()
                        .map(|_| Arc::new(Mutex::new(Vec::new())))
                        .collect();
                    let recording_checks: Vec<Box<dyn SyntaxCheck>> = checks
                        .iter()
                        .zip(&recordings)
                        .map(|(check, diagnostics)| {
                            Box::new(RecordingCheck {
                                check: check.as_ref(),
                                diagnostics: Arc::clone(diagnostics),
                            }) as Box<dyn SyntaxCheck>
                        })
                        .collect();
                    let full = validate(&root, language, &recording_checks, versions);
                    assert_eq!(full, validate(&root, language, checks, versions));
                    for (check, recorded) in checks.iter().zip(recordings) {
                        let alone =
                            validate(&root, language, std::slice::from_ref(check), versions);
                        let mut together = recorded.lock().clone();
                        together.sort_by(|a, b| {
                            a.range
                                .start()
                                .cmp(&b.range.start())
                                .then_with(|| a.code().cmp(b.code()))
                        });
                        assert_eq!(alone, together, "{} on {source}", check.name());
                    }
                }
            }
        }
    }

    #[test]
    fn syntax_validator_output_is_deterministic() {
        for (language, sources) in fixtures() {
            let checks = builtin_syntax_checks(language);
            for source in sources {
                let root = root(source, language, ParseMode::Full);
                for versions in versions() {
                    let first = validate(&root, language, checks, versions);
                    assert_eq!(first, validate(&root, language, checks, versions));
                    assert!(first.windows(2).all(|pair| {
                        (pair[0].range.start(), pair[0].code())
                            <= (pair[1].range.start(), pair[1].code())
                    }));
                }
            }
        }
    }

    #[test]
    fn syntax_validator_diagnostics_are_uncapped() {
        for (language, source) in [
            (
                Language::Java,
                format!("class C {{ void f() {{ {} }} }}", "break;".repeat(120)),
            ),
            (
                Language::Kotlin,
                format!("fun f() {{ {} }}", "break;".repeat(120)),
            ),
        ] {
            let root = root(&source, language, ParseMode::Full);
            let diagnostics = validate(
                &root,
                language,
                builtin_syntax_checks(language),
                TargetVersions::default(),
            );
            assert_eq!(
                diagnostics
                    .iter()
                    .filter(|d| matches!(d.code(), "J19001" | "K19001"))
                    .count(),
                120
            );
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            cases: 128,
            rng_seed: RngSeed::Fixed(7605),
            ..ProptestConfig::default()
        })]

        #[test]
        fn syntax_validator_handles_malformed_sources(
            arbitrary in prop::collection::vec(any::<char>(), 0..160),
            offset in any::<usize>(),
            removed in 0usize..32,
            inserted in "[a-z{}();@<>/=\\n ]{0,32}",
        ) {
            let arbitrary: String = arbitrary.into_iter().collect();
            for (language, seed) in [
                (Language::Java, JAVA_SOURCE),
                (Language::Kotlin, KOTLIN_SOURCE),
                (Language::KotlinScript, KOTLIN_SOURCE),
            ] {
                let start = offset % (seed.len() + 1);
                let end = (start + removed).min(seed.len());
                let mut mutated = seed.to_owned();
                mutated.replace_range(start..end, &inserted);
                for source in [&arbitrary, &mutated] {
                    for mode in [ParseMode::Full, ParseMode::Diet] {
                        let root = root(source, language, mode);
                        for versions in versions() {
                            validate(&root, language, builtin_syntax_checks(language), versions);
                        }
                    }
                }
            }
        }
    }

    /// Every built-in syntax check reports a code, so configuration can
    /// turn it off (REQ-3915).
    #[test]
    fn every_syntax_check_reports_a_code() {
        for language in [Language::Java, Language::Kotlin] {
            for check in builtin_syntax_checks(language) {
                assert!(
                    !check.codes().is_empty(),
                    "{} reports no code",
                    check.name()
                );
            }
        }
    }
}
