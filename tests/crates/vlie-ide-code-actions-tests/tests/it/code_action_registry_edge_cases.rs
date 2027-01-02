// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Edge-case unit tests for `code_actions/registry.rs`: availability gating,
//! `cli_option_keys`, `requires_input_prompt`, panic isolation across every
//! provider entry point, `salsa::Cancelled` propagation, unhandled quickfix
//! filtering, and multi-provider `preferred == false`.

use std::panic::AssertUnwindSafe;

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_formatter::imports::ImportLayout;
use vlie_ide_code_actions::code_actions::*;
use vlie_salsa::{AvailabilityLevel, SourceFile, TestDb, VlieDatabase};

fn sample_refactoring_data(action: &str) -> CodeActionData {
    CodeActionData::Refactoring {
        action: SmolStr::new(action),
        kind: CodeActionKind::Rewrite,
        start: 0,
        end: 5,
        options: Answers::new(),
    }
}

#[test]
fn registry_code_actions_with_options_returns_empty_when_not_semantic() {
    for level in [AvailabilityLevel::Lexical, AvailabilityLevel::FullyParsed] {
        let mut db = TestDb::at_availability(level);
        let text = "import a.Unused;\nclass A {}\n";
        let (file, _) = db.add_java(text);
        let diag = Diagnostic::with_args(
            DiagnosticKind::UnusedImport,
            TextRange::at(TextSize::from(0), TextSize::of("import a.Unused;")),
            [SmolStr::new("a.Unused")],
        );
        let listing = Listing {
            range: Some(TextRange::new(TextSize::from(0), TextSize::from(5))),
            diagnostics: std::slice::from_ref(&diag),
            shown: std::slice::from_ref(&diag),
            wanted: &|_| true,
            layout: &ImportLayout::default,
        };
        let actions =
            CodeActionRegistry::default().code_actions_with_options(db.db(), file, &listing, &[]);
        assert!(actions.is_empty());
    }
}

struct PromptedOptionProvider;

impl CodeActionProvider for PromptedOptionProvider {
    fn kind(&self) -> CodeActionKind {
        CodeActionKind::Rewrite
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn id(&self, _: &CodeActionData) -> SmolStr {
        SmolStr::new_static("prompted-opt")
    }

    fn options(
        &self,
        _: &VlieDatabase,
        _: SourceFile,
        data: &CodeActionData,
    ) -> Vec<RefactoringOption> {
        match data {
            CodeActionData::Refactoring { action, .. } if action == "prompted-opt" => {
                vec![RefactoringOption {
                    key: SmolStr::new_static("target"),
                    label: "Target name".to_owned(),
                    kind: OptionKind::Text,
                    default: None,
                }]
            }
            _ => Vec::new(),
        }
    }

    fn requires_input_prompt(&self, data: &CodeActionData) -> bool {
        matches!(data, CodeActionData::Refactoring { action, .. } if action == "prompted-opt")
    }
}

struct NoOptionProvider;

impl CodeActionProvider for NoOptionProvider {
    fn kind(&self) -> CodeActionKind {
        CodeActionKind::Rewrite
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn id(&self, _: &CodeActionData) -> SmolStr {
        SmolStr::new_static("no-opt")
    }
}

#[test]
fn registry_cli_option_keys_and_requires_input_prompt() {
    let mut db = TestDb::new();
    let (file, _) = db.add_java("class A {}\n");
    db.seal_workspace();

    static PROVIDERS: &[&dyn CodeActionProvider] = &[&NoOptionProvider, &PromptedOptionProvider];
    let registry = CodeActionRegistry::new(PROVIDERS);

    let prompted = sample_refactoring_data("prompted-opt");
    let unknown = sample_refactoring_data("unknown-action");
    let quickfix = CodeActionData::AddImport {
        fqn: SmolStr::new("a.B"),
    };

    assert_eq!(
        registry.cli_option_keys(db.db(), file, &prompted),
        vec![SmolStr::new_static("target")]
    );
    assert!(registry.cli_option_keys(db.db(), file, &unknown).is_empty());
    assert!(
        registry
            .cli_option_keys(db.db(), file, &quickfix)
            .is_empty()
    );

    assert!(registry.requires_input_prompt(db.db(), file, &prompted));
    assert!(!registry.requires_input_prompt(db.db(), file, &unknown));
    assert!(!registry.requires_input_prompt(db.db(), file, &quickfix));

    let defaults = CodeActionRegistry::default();
    assert!(
        defaults
            .cli_option_keys(db.db(), file, &quickfix)
            .is_empty()
    );
    assert!(!defaults.requires_input_prompt(db.db(), file, &quickfix));
}

struct PanickingSourceProvider;

impl CodeActionProvider for PanickingSourceProvider {
    fn kind(&self) -> CodeActionKind {
        CodeActionKind::OrganizeImports
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn id(&self, _: &CodeActionData) -> SmolStr {
        SmolStr::new_static("panic-source")
    }

    fn offer_file(
        &self,
        _: &[&dyn CodeActionProvider],
        _: &VlieDatabase,
        _: SourceFile,
        _: &[Diagnostic],
        _: &dyn Fn() -> ImportLayout,
    ) -> Vec<(String, CodeActionData)> {
        panic!("simulated source action panic")
    }
}

struct HealthySourceProvider;

impl CodeActionProvider for HealthySourceProvider {
    fn kind(&self) -> CodeActionKind {
        CodeActionKind::OrganizeImports
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn id(&self, _: &CodeActionData) -> SmolStr {
        SmolStr::new_static("healthy-source")
    }

    fn offer_file(
        &self,
        _: &[&dyn CodeActionProvider],
        _: &VlieDatabase,
        _: SourceFile,
        _: &[Diagnostic],
        _: &dyn Fn() -> ImportLayout,
    ) -> Vec<(String, CodeActionData)> {
        vec![(
            "Healthy source".to_owned(),
            CodeActionData::OrganizeImports {
                remove: Vec::new(),
                add: Vec::new(),
                thresholds: false,
            },
        )]
    }
}

struct PanickingRefactorProvider;

impl CodeActionProvider for PanickingRefactorProvider {
    fn kind(&self) -> CodeActionKind {
        CodeActionKind::Rewrite
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn id(&self, _: &CodeActionData) -> SmolStr {
        SmolStr::new_static("panic-refactor")
    }

    fn options(
        &self,
        _: &VlieDatabase,
        _: SourceFile,
        _: &CodeActionData,
    ) -> Vec<RefactoringOption> {
        panic!("simulated options panic")
    }

    fn cli_option_keys(&self, _: &VlieDatabase, _: SourceFile, _: &CodeActionData) -> Vec<SmolStr> {
        panic!("simulated cli_option_keys panic")
    }

    fn offer_range_with_options(
        &self,
        _: &VlieDatabase,
        _: SourceFile,
        _: TextRange,
        _: &[(String, String)],
    ) -> Vec<(String, CodeActionData)> {
        panic!("simulated offer_range_with_options panic")
    }
}

struct HealthyRefactorProvider;

impl CodeActionProvider for HealthyRefactorProvider {
    fn kind(&self) -> CodeActionKind {
        CodeActionKind::Rewrite
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn id(&self, _: &CodeActionData) -> SmolStr {
        SmolStr::new_static("healthy-refactor")
    }

    fn options(
        &self,
        _: &VlieDatabase,
        _: SourceFile,
        _: &CodeActionData,
    ) -> Vec<RefactoringOption> {
        vec![RefactoringOption {
            key: SmolStr::new_static("label"),
            label: "Label".to_owned(),
            kind: OptionKind::Text,
            default: None,
        }]
    }

    fn offer_range_with_options(
        &self,
        _: &VlieDatabase,
        _: SourceFile,
        _: TextRange,
        _: &[(String, String)],
    ) -> Vec<(String, CodeActionData)> {
        vec![(
            "Healthy refactor".to_owned(),
            sample_refactoring_data("healthy-refactor"),
        )]
    }
}

#[test]
fn registry_isolates_panics_in_offer_file_offer_range_options_and_cli_option_keys() {
    let mut db = TestDb::new();
    let (file, _) = db.add_java("class A {}\n");
    db.seal_workspace();

    static PROVIDERS: &[&dyn CodeActionProvider] = &[
        &PanickingSourceProvider,
        &HealthySourceProvider,
        &PanickingRefactorProvider,
        &HealthyRefactorProvider,
    ];
    let registry = CodeActionRegistry::new(PROVIDERS);

    let listing = Listing {
        range: Some(TextRange::new(TextSize::from(0), TextSize::from(5))),
        diagnostics: &[],
        shown: &[],
        wanted: &|_| true,
        layout: &ImportLayout::default,
    };
    let actions = registry.code_actions_with_options(db.db(), file, &listing, &[]);
    let ids: Vec<&str> = actions.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(ids, vec!["healthy-source", "healthy-refactor"]);

    let data = sample_refactoring_data("healthy-refactor");
    let opts = registry.options(db.db(), file, &data);
    assert_eq!(opts.len(), 1);
    assert_eq!(opts[0].key, "label");

    let cli_keys = registry.cli_option_keys(db.db(), file, &data);
    assert_eq!(cli_keys, vec![SmolStr::new_static("label")]);
}

struct CancellingQuickFixProvider;

impl CodeActionProvider for CancellingQuickFixProvider {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::UnresolvedName]
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn id(&self, _: &CodeActionData) -> SmolStr {
        SmolStr::new_static("cancel-quickfix")
    }

    fn offer(
        &self,
        _: &mut CodeActionContext<'_>,
        _: &Diagnostic,
    ) -> Vec<(String, CodeActionData)> {
        std::panic::resume_unwind(Box::new(salsa::Cancelled::Local))
    }
}

struct CancellingSourceProvider;

impl CodeActionProvider for CancellingSourceProvider {
    fn kind(&self) -> CodeActionKind {
        CodeActionKind::OrganizeImports
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn id(&self, _: &CodeActionData) -> SmolStr {
        SmolStr::new_static("cancel-source")
    }

    fn offer_file(
        &self,
        _: &[&dyn CodeActionProvider],
        _: &VlieDatabase,
        _: SourceFile,
        _: &[Diagnostic],
        _: &dyn Fn() -> ImportLayout,
    ) -> Vec<(String, CodeActionData)> {
        std::panic::resume_unwind(Box::new(salsa::Cancelled::Local))
    }
}

struct CancellingRefactorProvider;

impl CodeActionProvider for CancellingRefactorProvider {
    fn kind(&self) -> CodeActionKind {
        CodeActionKind::Rewrite
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn id(&self, _: &CodeActionData) -> SmolStr {
        SmolStr::new_static("cancel-refactor")
    }

    fn options(
        &self,
        _: &VlieDatabase,
        _: SourceFile,
        _: &CodeActionData,
    ) -> Vec<RefactoringOption> {
        std::panic::resume_unwind(Box::new(salsa::Cancelled::Local))
    }

    fn cli_option_keys(&self, _: &VlieDatabase, _: SourceFile, _: &CodeActionData) -> Vec<SmolStr> {
        std::panic::resume_unwind(Box::new(salsa::Cancelled::Local))
    }

    fn offer_range_with_options(
        &self,
        _: &VlieDatabase,
        _: SourceFile,
        _: TextRange,
        _: &[(String, String)],
    ) -> Vec<(String, CodeActionData)> {
        std::panic::resume_unwind(Box::new(salsa::Cancelled::Local))
    }
}

#[test]
fn registry_propagates_salsa_cancelled_without_swallowing() {
    let mut db = TestDb::new();
    let (file, _) = db.add_java("class A {}\n");
    db.seal_workspace();

    let diag = Diagnostic::with_args(
        DiagnosticKind::UnresolvedName,
        TextRange::new(TextSize::from(0), TextSize::from(5)),
        [SmolStr::new("x")],
    );

    static QUICK: &[&dyn CodeActionProvider] = &[&CancellingQuickFixProvider];
    let quick_res = salsa::Cancelled::catch(AssertUnwindSafe(|| {
        CodeActionRegistry::new(QUICK).code_actions(
            db.db(),
            file,
            &Listing {
                range: None,
                diagnostics: std::slice::from_ref(&diag),
                shown: &[],
                wanted: &|k| k == CodeActionKind::QuickFix,
                layout: &ImportLayout::default,
            },
        )
    }));
    assert!(matches!(quick_res, Err(salsa::Cancelled::Local)));

    static SOURCE: &[&dyn CodeActionProvider] = &[&CancellingSourceProvider];
    let source_res = salsa::Cancelled::catch(AssertUnwindSafe(|| {
        CodeActionRegistry::new(SOURCE).code_actions(
            db.db(),
            file,
            &Listing {
                range: None,
                diagnostics: &[],
                shown: &[],
                wanted: &|k| k == CodeActionKind::OrganizeImports,
                layout: &ImportLayout::default,
            },
        )
    }));
    assert!(matches!(source_res, Err(salsa::Cancelled::Local)));

    static REFACTOR: &[&dyn CodeActionProvider] = &[&CancellingRefactorProvider];
    let refactor_registry = CodeActionRegistry::new(REFACTOR);
    let range_res = salsa::Cancelled::catch(AssertUnwindSafe(|| {
        refactor_registry.code_actions(
            db.db(),
            file,
            &Listing {
                range: Some(TextRange::new(TextSize::from(0), TextSize::from(5))),
                diagnostics: &[],
                shown: &[],
                wanted: &|k| k == CodeActionKind::Rewrite,
                layout: &ImportLayout::default,
            },
        )
    }));
    assert!(matches!(range_res, Err(salsa::Cancelled::Local)));

    let data = sample_refactoring_data("cancel-refactor");
    let opts_res = salsa::Cancelled::catch(AssertUnwindSafe(|| {
        refactor_registry.options(db.db(), file, &data)
    }));
    assert!(matches!(opts_res, Err(salsa::Cancelled::Local)));

    let keys_res = salsa::Cancelled::catch(AssertUnwindSafe(|| {
        refactor_registry.cli_option_keys(db.db(), file, &data)
    }));
    assert!(matches!(keys_res, Err(salsa::Cancelled::Local)));
}

struct UnhandledOfferProvider;

impl CodeActionProvider for UnhandledOfferProvider {
    fn handles_diagnostic_code_action(&self, _: &CodeActionData) -> bool {
        false
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::UnresolvedName]
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn id(&self, _: &CodeActionData) -> SmolStr {
        SmolStr::new_static("unhandled-offer")
    }

    fn offer(
        &self,
        _: &mut CodeActionContext<'_>,
        _: &Diagnostic,
    ) -> Vec<(String, CodeActionData)> {
        vec![(
            "Should be skipped".to_owned(),
            CodeActionData::ReplaceText {
                start: 0,
                end: 1,
                text: SmolStr::new("x"),
                import: None,
            },
        )]
    }
}

struct FixAlphaProvider;

impl CodeActionProvider for FixAlphaProvider {
    fn handles_diagnostic_code_action(&self, data: &CodeActionData) -> bool {
        matches!(data, CodeActionData::AddImport { .. })
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::UnresolvedName]
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn id(&self, _: &CodeActionData) -> SmolStr {
        SmolStr::new_static("fix-alpha")
    }

    fn offer(
        &self,
        _: &mut CodeActionContext<'_>,
        _: &Diagnostic,
    ) -> Vec<(String, CodeActionData)> {
        vec![(
            "Alpha".to_owned(),
            CodeActionData::AddImport {
                fqn: SmolStr::new("a.Alpha"),
            },
        )]
    }
}

struct FixBetaProvider;

impl CodeActionProvider for FixBetaProvider {
    fn handles_diagnostic_code_action(&self, data: &CodeActionData) -> bool {
        matches!(data, CodeActionData::RemoveImport { .. })
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::UnresolvedName]
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn id(&self, _: &CodeActionData) -> SmolStr {
        SmolStr::new_static("fix-beta")
    }

    fn offer(
        &self,
        _: &mut CodeActionContext<'_>,
        _: &Diagnostic,
    ) -> Vec<(String, CodeActionData)> {
        vec![(
            "Beta".to_owned(),
            CodeActionData::RemoveImport { start: 0, end: 1 },
        )]
    }
}

#[test]
fn registry_skips_unhandled_quickfix_and_clears_preferred_when_two_providers_offer() {
    let mut db = TestDb::new();
    let (file, _) = db.add_java("class A {}\n");
    db.seal_workspace();

    let diag = Diagnostic::with_args(
        DiagnosticKind::UnresolvedName,
        TextRange::new(TextSize::from(0), TextSize::from(5)),
        [SmolStr::new("x")],
    );

    static UNHANDLED: &[&dyn CodeActionProvider] = &[&UnhandledOfferProvider];
    let skipped = CodeActionRegistry::new(UNHANDLED).code_actions(
        db.db(),
        file,
        &Listing {
            range: None,
            diagnostics: std::slice::from_ref(&diag),
            shown: &[],
            wanted: &|k| k == CodeActionKind::QuickFix,
            layout: &ImportLayout::default,
        },
    );
    assert!(
        skipped.is_empty(),
        "provider returning false from handles_diagnostic_code_action must be skipped"
    );

    static TWO_PROVIDERS: &[&dyn CodeActionProvider] = &[&FixAlphaProvider, &FixBetaProvider];
    let offered = CodeActionRegistry::new(TWO_PROVIDERS).code_actions(
        db.db(),
        file,
        &Listing {
            range: None,
            diagnostics: std::slice::from_ref(&diag),
            shown: &[],
            wanted: &|k| k == CodeActionKind::QuickFix,
            layout: &ImportLayout::default,
        },
    );
    assert_eq!(offered.len(), 2);
    assert!(
        offered.iter().all(|action| !action.preferred),
        "when two distinct providers each offer 1 fix for the same diagnostic, neither is preferred"
    );
}
