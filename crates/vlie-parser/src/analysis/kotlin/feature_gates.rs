// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! K27010 — KTrailingCommaBelowMinVersion
//! K27011 — KMultiDollarInterpolationBelowMinVersion
//! K27014 — KExplicitBackingFieldBelowMinVersion
//! K27015 — KLocalTypeAliasNotEnabled
//! K27016 — KCollectionLiteralNotEnabled
//! K27017 — KContractSyntaxNotEnabled
//!
//! Reports syntax whose language feature the file's compilation doesn't
//! enable. [`vlie_common::KOTLIN_FEATURES`] holds the release that turns each
//! feature on and its opt-in flag, so a gate here names only the feature and
//! the syntax that needs it. An experimental feature has no release, and only
//! its flag or `-XXLanguage:+Feature` admits it.

use rowan::TextRange;
use vlie_common::{Diagnostic, DiagnosticKind, FileId, Language, SyntaxKind};

use crate::analysis::{ParentMap, SyntaxCheck, SyntaxContext};
use crate::parser::SyntaxNode;

/// A language feature some syntax needs.
struct FeatureGate {
    /// The feature's `LanguageFeature` name.
    feature: &'static str,
    code: DiagnosticKind,
    /// Where `node` uses the feature, or `None` when it doesn't.
    used_at: fn(node: &SyntaxNode) -> Option<TextRange>,
}

const GATES: &[FeatureGate] = &[
    FeatureGate {
        feature: "TrailingCommas",
        code: DiagnosticKind::KTrailingCommaBelowMinVersion,
        used_at: trailing_comma,
    },
    FeatureGate {
        feature: "MultiDollarInterpolation",
        code: DiagnosticKind::KMultiDollarInterpolationBelowMinVersion,
        used_at: multi_dollar_prefix,
    },
    FeatureGate {
        feature: "ExplicitBackingFields",
        code: DiagnosticKind::KExplicitBackingFieldBelowMinVersion,
        used_at: explicit_backing_field,
    },
    FeatureGate {
        feature: "LocalTypeAliases",
        code: DiagnosticKind::KLocalTypeAliasNotEnabled,
        used_at: local_type_alias,
    },
    FeatureGate {
        feature: "CollectionLiterals",
        code: DiagnosticKind::KCollectionLiteralNotEnabled,
        used_at: collection_literal_value,
    },
    FeatureGate {
        feature: "ContractSyntaxV2",
        code: DiagnosticKind::KContractSyntaxNotEnabled,
        used_at: contract_clause,
    },
];

/// The comma before a list's closing token. An enum's entries could always
/// end with one; it ends the last entry and no closing token follows it there.
fn trailing_comma(node: &SyntaxNode) -> Option<TextRange> {
    let mut comma = None;
    for element in node.children_with_tokens() {
        match element.kind() {
            kind if kind.is_trivia() => {}
            SyntaxKind::COMMA => comma = Some(element.text_range()),
            SyntaxKind::R_PAREN | SyntaxKind::R_BRACKET | SyntaxKind::GT | SyntaxKind::ARROW => {
                return comma;
            }
            _ => comma = None,
        }
    }
    // The `->` after a lambda's parameters is outside their list.
    comma.filter(|_| node.kind() == SyntaxKind::KT_LAMBDA_PARAM_LIST)
}

/// The `$$` prefix of a string template.
fn multi_dollar_prefix(node: &SyntaxNode) -> Option<TextRange> {
    if node.kind() != SyntaxKind::KT_STRING_TEMPLATE_EXPR {
        return None;
    }
    node.children_with_tokens()
        .find(|e| e.kind() == SyntaxKind::INTERPOLATION_PREFIX)
        .map(|prefix| prefix.text_range())
}

fn explicit_backing_field(node: &SyntaxNode) -> Option<TextRange> {
    (node.kind() == SyntaxKind::KT_BACKING_FIELD).then(|| node.text_range())
}

/// A `typealias` in a function, lambda, or initializer block. K27009 gates
/// one in a class body.
fn local_type_alias(node: &SyntaxNode) -> Option<TextRange> {
    let local = node.kind() == SyntaxKind::KT_TYPEALIAS_DECL
        && node.parent().is_some_and(|parent| {
            !matches!(
                parent.kind(),
                SyntaxKind::KT_SOURCE_FILE | SyntaxKind::KT_CLASS_BODY
            )
        });
    local.then(|| node.text_range())
}

/// A `[...]` that isn't an annotation argument or the default value of an
/// annotation class's parameter, where the feature isn't needed.
fn collection_literal_value(node: &SyntaxNode) -> Option<TextRange> {
    if node.kind() != SyntaxKind::KT_COLLECTION_LITERAL_EXPR {
        return None;
    }
    for ancestor in node.ancestors().skip(1) {
        match ancestor.kind() {
            SyntaxKind::KT_COLLECTION_LITERAL_EXPR => return None,
            SyntaxKind::KT_ANNOTATION => return None,
            SyntaxKind::KT_CLASS_DECL if is_annotation_class(&ancestor) => return None,
            SyntaxKind::KT_CLASS_BODY | SyntaxKind::KT_BLOCK | SyntaxKind::KT_CLASS_DECL => break,
            _ => {}
        }
    }
    Some(node.text_range())
}

fn is_annotation_class(node: &SyntaxNode) -> bool {
    node.children()
        .filter(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)
        .flat_map(|modifiers| modifiers.children_with_tokens())
        .filter_map(|e| e.into_token())
        .any(|t| t.kind() == SyntaxKind::IDENT && t.text() == "annotation")
}

/// The effects of a `contract [...]` clause. kotlinc checks the clause only
/// in a file that imports from `kotlin.contracts`, without which no effect
/// resolves and it ignores the clause.
fn contract_clause(node: &SyntaxNode) -> Option<TextRange> {
    if !matches!(
        node.kind(),
        SyntaxKind::KT_FUN_DECL | SyntaxKind::KT_GETTER | SyntaxKind::KT_SETTER
    ) {
        return None;
    }
    let mut clause = node
        .children_with_tokens()
        .filter(|e| !e.kind().is_trivia())
        .skip_while(|e| {
            e.as_token()
                .is_none_or(|t| t.kind() != SyntaxKind::IDENT || t.text() != "contract")
        })
        .skip(1);
    let open = clause
        .next()
        .filter(|e| e.kind() == SyntaxKind::L_BRACKET)?;
    let range = match clause.find(|e| e.kind() == SyntaxKind::R_BRACKET) {
        Some(close) => open.text_range().cover(close.text_range()),
        None => open.text_range(),
    };
    imports_contracts(node).then_some(range)
}

fn imports_contracts(node: &SyntaxNode) -> bool {
    node.ancestors()
        .last()
        .into_iter()
        .flat_map(|root| root.children())
        .filter(|c| c.kind() == SyntaxKind::KT_IMPORT_DIRECTIVE)
        .any(|import| {
            let mut segments = import
                .children()
                .filter(|c| c.kind() == SyntaxKind::KT_NAME_REF);
            segments
                .next()
                .is_some_and(|n| n.text().to_string().trim() == "kotlin")
                && segments.next().is_some_and(|n| n.text() == "contracts")
        })
}

/// Reports each use of a feature of [`GATES`] the compilation doesn't enable.
pub(super) struct FeatureGateCheck;

/// The node kinds [`FeatureGateCheck`] inspects: those holding a
/// comma-separated list and those the other gates look at.
pub(super) const GATED_KINDS: &[SyntaxKind] = &[
    SyntaxKind::KT_PARAM_LIST,
    SyntaxKind::KT_CLASS_PARAM_LIST,
    SyntaxKind::KT_LAMBDA_PARAM_LIST,
    SyntaxKind::KT_VALUE_ARG_LIST,
    SyntaxKind::KT_TYPE_ARG_LIST,
    SyntaxKind::KT_TYPE_PARAM_LIST,
    SyntaxKind::KT_CONTEXT_RECEIVER_LIST,
    SyntaxKind::KT_DESTRUCTURING_DECL,
    SyntaxKind::KT_COLLECTION_LITERAL_EXPR,
    SyntaxKind::KT_INDEX_EXPR,
    SyntaxKind::KT_WHEN_ENTRY,
    SyntaxKind::KT_STRING_TEMPLATE_EXPR,
    SyntaxKind::KT_BACKING_FIELD,
    SyntaxKind::KT_TYPEALIAS_DECL,
    SyntaxKind::KT_FUN_DECL,
    SyntaxKind::KT_GETTER,
    SyntaxKind::KT_SETTER,
];

impl SyntaxCheck for FeatureGateCheck {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::KTrailingCommaBelowMinVersion,
            DiagnosticKind::KMultiDollarInterpolationBelowMinVersion,
            DiagnosticKind::KExplicitBackingFieldBelowMinVersion,
            DiagnosticKind::KLocalTypeAliasNotEnabled,
            DiagnosticKind::KCollectionLiteralNotEnabled,
            DiagnosticKind::KContractSyntaxNotEnabled,
        ]
    }

    fn name(&self) -> &'static str {
        "KFeatureGateCheck"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        parent_map: &ParentMap,
        file: FileId,
        language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        self.visit_with_context(
            node,
            parent_map,
            &SyntaxContext::new(Default::default()),
            file,
            language,
            out,
        );
    }

    fn visit_with_context(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        context: &SyntaxContext,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        for gate in GATES {
            if context
                .target_versions()
                .kotlin_feature_enabled(gate.feature)
            {
                continue;
            }
            if let Some(range) = (gate.used_at)(node) {
                out.push(Diagnostic::new(gate.code, range));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::test_support::check_kotlin_with_version;
    use vlie_common::{KotlinFeatures, KotlinVersion, TargetVersions};

    fn codes(source: &str, version: KotlinVersion, args: &[&str]) -> Vec<(DiagnosticKind, String)> {
        let versions = TargetVersions {
            kotlin: version,
            kotlin_features: KotlinFeatures::from_compiler_args(args),
            ..TargetVersions::default()
        };
        check_kotlin_with_version(source, FeatureGateCheck, versions)
            .into_iter()
            .map(|d| (d.kind, source[d.range].trim().to_string()))
            .collect()
    }

    /// Every gate below its release, at its release, and with its opt-in.
    #[test]
    fn each_feature_needs_its_release_or_its_opt_in() {
        use DiagnosticKind as D;
        let v = KotlinVersion::new;
        let cases: &[(&str, D, &str, Option<KotlinVersion>, &str)] = &[
            (
                "fun f(a: Int,) {}",
                D::KTrailingCommaBelowMinVersion,
                ",",
                Some(v(1, 4)),
                "-XXLanguage:+TrailingCommas",
            ),
            (
                "val a = $$\"$$x\"",
                D::KMultiDollarInterpolationBelowMinVersion,
                "$$",
                Some(v(2, 2)),
                "-Xmulti-dollar-interpolation",
            ),
            (
                "class C { val a: Any\n  field = 1\n}",
                D::KExplicitBackingFieldBelowMinVersion,
                "field = 1",
                Some(v(2, 4)),
                "-Xexplicit-backing-fields",
            ),
            (
                "fun f() { typealias A = Int }",
                D::KLocalTypeAliasNotEnabled,
                "typealias A = Int",
                None,
                "-Xlocal-type-aliases",
            ),
            (
                "val a = [1, [2]]",
                D::KCollectionLiteralNotEnabled,
                "[1, [2]]",
                None,
                "-Xcollection-literals",
            ),
            (
                "import kotlin.contracts.*\nfun f() contract [returns()] {}",
                D::KContractSyntaxNotEnabled,
                "[returns()]",
                None,
                "-XXLanguage:+ContractSyntaxV2",
            ),
        ];
        for &(source, code, text, since, opt_in) in cases {
            let expected = vec![(code, text.to_string())];
            let before = match since {
                Some(KotlinVersion { major: 1, .. }) => v(1, 3),
                Some(KotlinVersion { major, minor }) => v(major, minor - 1),
                None => KotlinVersion::LATEST,
            };
            assert_eq!(codes(source, before, &[]), expected, "{source}");
            assert_eq!(codes(source, before, &[opt_in]), vec![], "{source}");
            if let Some(since) = since {
                assert_eq!(codes(source, since, &[]), vec![], "{source}");
            }
        }
    }

    #[test]
    fn syntax_that_never_needed_a_feature_is_clean() {
        for source in [
            "enum class E { A, B, }",
            "typealias A = Int",
            "@A([1, 2]) val a = 1",
            "annotation class A(val a: IntArray = [1])",
            "fun f() contract [returns()] {}",
            "val a = \"$x\"",
        ] {
            assert_eq!(
                codes(source, KotlinVersion::new(1, 3), &[]),
                vec![],
                "{source}"
            );
        }
    }
    fn kotlin(major: u8, minor: u8) -> TargetVersions {
        TargetVersions {
            kotlin: KotlinVersion::new(major, minor),
            ..TargetVersions::default()
        }
    }

    fn trailing_commas(source: &str, version: TargetVersions) -> Vec<Diagnostic> {
        check_kotlin_with_version(source, FeatureGateCheck, version)
    }

    #[test]
    fn trailing_comma_fires_below_1_4_in_every_list() {
        for source in [
            "fun f(a: Int,) {}",
            "class C(val a: Int,)",
            "val x = f(1, 2,)",
            "fun <T,> g() {}",
            "val y: Map<Int, Int,> = m",
            "val l = { a: Int, -> a }",
            "val (p, q,) = pair",
            "val i = arr[1, 2,]",
            "@N([1, 2,]) class K",
            "context(a: A,) fun c() {}",
            "val w = when (x) { 1, 2, -> 3 else -> 4 }",
            "val t: (Int, Int,) -> Unit = g",
            "@A(1,) class D",
            "fun h(x: Int,\n) {}",
        ] {
            let diags = trailing_commas(source, kotlin(1, 3));
            assert_eq!(diags.len(), 1, "{source}");
            assert_eq!(diags[0].kind, DiagnosticKind::KTrailingCommaBelowMinVersion);
        }
    }

    #[test]
    fn trailing_comma_ok_at_1_4() {
        let diags = trailing_commas("fun f(a: Int,) = f(1,)", kotlin(1, 4));
        assert!(diags.is_empty());
    }

    #[test]
    fn trailing_comma_ignores_ordinary_separators_and_nested_lists() {
        for source in [
            "fun f(a: Int, b: Int) = g(h(1, 2), 3)",
            "val w = when (x) { 1, 2 -> 3 else -> 4 }",
            "val l = { a: Int, b: Int -> a }",
            "val m: Map<Int, List<Int>> = m",
        ] {
            assert!(trailing_commas(source, kotlin(1, 3)).is_empty(), "{source}");
        }
    }

    #[test]
    fn trailing_comma_is_reported_once_at_the_comma() {
        let source = "val x = f(g(1,), 2,)";
        let diags = trailing_commas(source, kotlin(1, 3));
        assert_eq!(diags.len(), 2);
        for d in &diags {
            assert_eq!(&source[std::ops::Range::<usize>::from(d.range)], ",");
        }
    }

    #[test]
    fn trailing_comma_survives_malformed_input() {
        let diags = trailing_commas("fun f(a: Int,", kotlin(1, 3));
        assert!(diags.is_empty());
    }

    fn multi_dollar(source: &str, version: TargetVersions) -> Vec<Diagnostic> {
        check_kotlin_with_version(source, FeatureGateCheck, version)
    }

    #[test]
    fn multi_dollar_fires_below_2_2() {
        for source in [
            "val s = $$\"a$$b\"",
            "val s = $$$\"a\"",
            "val s = $\"a\"",
            "val s = $$\"\"\"a$$b\"\"\"",
        ] {
            let diags = multi_dollar(source, kotlin(2, 1));
            assert_eq!(diags.len(), 1, "{source}");
            assert_eq!(
                diags[0].kind,
                DiagnosticKind::KMultiDollarInterpolationBelowMinVersion
            );
            assert!(
                source[std::ops::Range::<usize>::from(diags[0].range)]
                    .chars()
                    .all(|c| c == '$'),
                "{source}"
            );
        }
    }

    #[test]
    fn multi_dollar_admitted_by_opt_in_below_2_2() {
        let mut versions = kotlin(2, 1);
        versions.kotlin_features =
            vlie_common::KotlinFeatures::from_compiler_args(&["-Xmulti-dollar-interpolation"]);
        assert!(multi_dollar("val s = $$\"a$$b\"", versions).is_empty());
    }

    #[test]
    fn multi_dollar_ok_at_2_2() {
        assert!(multi_dollar("val s = $$\"a$$b\"", kotlin(2, 2)).is_empty());
    }

    #[test]
    fn multi_dollar_ignores_ordinary_templates_and_literal_dollars() {
        for source in [
            "val s = \"a$b ${c}\"",
            "val s = \"\"\"$$ price\"\"\"",
            "val s = \"\\$\"",
        ] {
            assert!(multi_dollar(source, kotlin(2, 1)).is_empty(), "{source}");
        }
    }
}
