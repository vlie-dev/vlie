// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The requirement that withholds an error javac reports on a fixture, so
//! that the comparison with the recorded verdict records the difference
//! instead of failing on it (REQ-5351).

use rowan::{TextRange, TextSize};
use vlie_core::Language;
use vlie_diagnostics::{Diagnostic, DiagnosticKind, JavacStage, Severity};
use vlie_fixtures::{VerdictDiagnostic, javac_column_offset};
use vlie_hir_queries::{BodyWithSourceMap, Expr, file_functions, function_body};
use vlie_parse_queries::SyntaxNode;
use vlie_parse_queries::parser::SyntaxToken;
use vlie_parse_queries::positioning::token_at_offset;
use vlie_salsa::SourceFile;
use vlie_syntax_kind::SyntaxKind;
use vlie_type_model::{Nullability, Type, TypeKind};

use crate::GoldWriter;

/// No Error that exists only because of an earlier finding's Error value.
const FOLLOW_ON: &str = "REQ-5352";

/// No `J00001` at a replacement character `J00033` is reported at.
const UNDECODABLE: &str = "REQ-4076";

/// No module-dependent check between a file with a build module and one
/// without.
const UNKNOWN_MODULE: &str = "REQ-1112";
const MODULE_DEPENDENT_CODES: [&str; 4] = ["J05001", "J05002", "J05015", "J25047"];

/// No unresolved name where the class path is known to be incomplete.
const INCOMPLETE_CLASS_PATH: &str = "REQ-1113";

/// No exhaustiveness error for a switch whose sealed hierarchy is incomplete.
const INCOMPLETE_HIERARCHY: &str = "REQ-5053";
const EXHAUSTIVENESS_CODES: [&str; 2] = ["J22001", "J22002"];

/// No exception a `try` never throws where a call in it is unresolved.
const UNKNOWN_CALLEE: &str = "REQ-5105";
const NEVER_THROWN_CODES: [&str; 1] = ["J23003"];

/// No check of the methods a class inherits when a supertype is unresolved.
const UNRESOLVED_SUPERTYPE: [(&str, &str); 4] = [
    ("J13008", "REQ-6846"),
    ("J13010", "REQ-4759"),
    ("J13026", "REQ-4759"),
    ("J13027", "REQ-4759"),
];

/// No unresolved documentation reference in a file where an import or a
/// supertype is unresolved, which could hold what the reference names.
const UNRESOLVED_REFERENCE: &str = "REQ-9650";
const REFERENCE_CODES: [&str; 1] = ["J28023"];

/// The codes flow analysis reports for no body that holds a recovery node.
const RECOVERED_BODY: &str = "REQ-2723";
const RECOVERED_BODY_CODES: [&str; 7] = [
    "J20001", "J20003", "J20006", "J20007", "J22001", "J50002", "J50003",
];

impl GoldWriter {
    /// The requirement that withholds the `codes` the recorded error
    /// `diagnostic` maps to at its position, or `None` when Vlie should
    /// report one of them there. `reported` holds the diagnostics of each
    /// embedded file, in the order of [`GoldWriter::files`].
    pub fn withholding_requirement(
        &self,
        diagnostic: &VerdictDiagnostic,
        codes: &[String],
        reported: &[Vec<Diagnostic>],
    ) -> Option<&'static str> {
        let all_in = |known: &[&str]| codes.iter().all(|code| known.contains(&code.as_str()));
        let follow_on = codes.iter().all(|code| follows_a_parse(code));
        if diagnostic.line == 0 {
            // javac gives no position to an error about a module it can't
            // complete, for which a descriptor without its declaration is
            // already reported.
            let incomplete =
                (0..self.files().len()).any(|i| self.reports_a_missing_module(i, reported));
            return (follow_on && incomplete).then_some(FOLLOW_ON);
        }
        let (index, at) = self.recorded_position(diagnostic)?;
        let file = self.source_file(index);
        let errors: Vec<&Diagnostic> = reported
            .get(index)?
            .iter()
            .filter(|d| d.kind.default_severity() == Severity::Error)
            .collect();
        // javac reads a descriptor it finds no declaration in as an ordinary
        // file without a package, and reports that at its start.
        let first_line = self.files()[index].first_line + 1;
        if follow_on
            && diagnostic.line == first_line
            && self.reports_a_missing_module(index, reported)
        {
            return Some(FOLLOW_ON);
        }
        // A structural creation check needs the type that the parser already
        // found missing. javac also asks for its arguments at the next token.
        if diagnostic.key == "compiler.err.expected2"
            && codes.iter().any(|code| code == "J01090")
            && self.creation_type_missing(file, at, &errors)
        {
            return Some(FOLLOW_ON);
        }
        if diagnostic.key == "compiler.err.mod.not.allowed.here"
            && codes.iter().any(|code| code == "J02010")
            && self.reported_record_component_modifier(file, at, &errors)
        {
            return Some("REQ-4815");
        }
        if matches!(
            diagnostic.key.as_str(),
            "compiler.err.illegal.start.of.type" | "compiler.err.expected3"
        ) && self.reported_restricted_record_header(file, at, &diagnostic.key, &errors)
        {
            return Some("REQ-4187");
        }
        if diagnostic.key == "compiler.err.feature.not.supported.in.source.plural"
            && diagnostic.fragment.as_deref() == Some("compiler.misc.feature.records")
            && self.uses_record_as_a_type_before_records(file, at, &reported[index])
        {
            return Some("REQ-4187");
        }
        if codes.iter().any(|code| code == "J00001")
            && errors
                .iter()
                .any(|d| d.kind == DiagnosticKind::IllegalCharForEncoding && d.range.start() == at)
        {
            return Some(UNDECODABLE);
        }
        if all_in(&MODULE_DEPENDENT_CODES) && self.compares_with_an_unknown_module(index, at) {
            return Some(UNKNOWN_MODULE);
        }
        // One unresolved name's key maps to every code that can answer it, and
        // the ones withheld are those Vlie answers it with.
        let unresolved = codes.iter().any(|code| {
            DiagnosticKind::from_code(code).is_some_and(DiagnosticKind::is_unresolved_name)
        });
        if unresolved && self.header().workspace_classpath.as_deref() == Some("incomplete") {
            return Some(INCOMPLETE_CLASS_PATH);
        }
        if all_in(&EXHAUSTIVENESS_CODES)
            && self.selects_an_incomplete_hierarchy(index, at, reported)
        {
            return Some(INCOMPLETE_HIERARCHY);
        }
        if all_in(&NEVER_THROWN_CODES)
            && let Some(clause) = self.enclosing(file, at, SyntaxKind::CATCH_CLAUSE)
            && let Some(body) = clause
                .parent()
                .and_then(|statement| statement.children().find(|c| c.kind() == SyntaxKind::BLOCK))
            && holds_unresolved(&body, &errors)
        {
            return Some(UNKNOWN_CALLEE);
        }
        if let [code] = codes
            && let Some((_, requirement)) = UNRESOLVED_SUPERTYPE.iter().find(|(c, _)| c == code)
            && [SyntaxKind::CLASS_DECL, SyntaxKind::INTERFACE_DECL]
                .into_iter()
                .filter_map(|kind| self.enclosing(file, at, kind))
                .filter(|declaration| written_range(declaration).start() == at)
                .any(|declaration| {
                    declaration
                        .children()
                        .filter(|clause| is_supertype_clause(clause.kind()))
                        .any(|clause| holds_unresolved(&clause, &errors))
                })
        {
            return Some(requirement);
        }
        if all_in(&REFERENCE_CODES) && self.leaves_a_scope_open(file, &errors) {
            return Some(UNRESOLVED_REFERENCE);
        }
        if all_in(&RECOVERED_BODY_CODES) && self.lies_in_a_recovered_body(file, at) {
            return Some(RECOVERED_BODY);
        }
        (follow_on && self.follows_a_reported_part(file, at, &errors)).then_some(FOLLOW_ON)
    }

    /// Whether the selector of the `switch` at `at` has a sealed type whose
    /// hierarchy is incomplete: its `permits` clause, or that of a type below
    /// it, names an unresolved type.
    fn selects_an_incomplete_hierarchy(
        &self,
        index: usize,
        at: TextSize,
        reported: &[Vec<Diagnostic>],
    ) -> bool {
        let db = self.test_db().db();
        let from = self.source_file(index).file_id(db);
        // The innermost switch around `at`, because a node may start with the
        // whitespace before it.
        let selected = file_functions(db, self.source_file(index))
            .into_iter()
            .flat_map(|func| {
                let body = function_body(db, func);
                let body_base = vlie_hir_queries::body_base_offset(db, func);
                let switches = body.body.exprs.iter().filter_map(|(id, expr)| match expr {
                    Expr::Match { scrutinee, .. } => {
                        let switch = body
                            .source_map
                            .expr_source(id)?
                            .as_ref()?
                            .file_range(body_base);
                        switch
                            .contains(at)
                            .then_some((switch.len(), func, *scrutinee))
                    }
                    _ => None,
                });
                switches.collect::<Vec<_>>()
            })
            .min_by_key(|(len, ..)| *len)
            .and_then(|(_, func, selector)| {
                vlie_inference_bodies::inference(db, func)
                    .expr_types
                    .get(selector)
            });
        let Some(selected) = selected else {
            return false;
        };
        let view = vlie_declaration_index::ClassViewKey::of_file(db, from);
        reported.iter().enumerate().any(|(file, diagnostics)| {
            let source = self.source_file(file);
            diagnostics
                .iter()
                .filter(|d| d.kind.is_unresolved_name())
                .filter_map(|d| self.enclosing(source, d.range.start(), SyntaxKind::PERMITS_LIST))
                .filter_map(|clause| declared_type(db, source, &clause.parent()?))
                .any(|incomplete| {
                    vlie_inference_bodies::SubtypeChecker::new(db, view)
                        .is_subtype(incomplete, selected)
                })
        })
    }

    /// Whether an import or a supertype clause of `file` holds a name that is
    /// reported as unresolved.
    fn leaves_a_scope_open(&self, file: SourceFile, errors: &[&Diagnostic]) -> bool {
        errors
            .iter()
            .filter(|d| d.kind.is_unresolved_name())
            .any(|d| {
                [
                    SyntaxKind::IMPORT_DECL,
                    SyntaxKind::SUPER_CLASS,
                    SyntaxKind::EXTENDS_LIST,
                    SyntaxKind::IMPLEMENTS_LIST,
                ]
                .into_iter()
                .any(|kind| self.enclosing(file, d.range.start(), kind).is_some())
            })
    }

    /// The innermost node of `kind` around the token at `at`.
    fn enclosing(&self, file: SourceFile, at: TextSize, kind: SyntaxKind) -> Option<SyntaxNode> {
        let root = vlie_parse_queries::queries::full_cst(self.test_db().db(), file).cst();
        let token = token_at_offset(&root, at).right_biased()?;
        token.parent_ancestors().find(|node| node.kind() == kind)
    }

    /// Whether the file at `index` is a module descriptor that declares no
    /// module, which an Error in it reports: it has no declaration, or one
    /// recovery read without its `module` word, as after a lone `open`.
    fn reports_a_missing_module(&self, index: usize, reported: &[Vec<Diagnostic>]) -> bool {
        let is_error = |d: &Diagnostic| d.kind.default_severity() == Severity::Error;
        self.logical_path(index).ends_with("module-info.java")
            && reported.get(index).is_some_and(|d| d.iter().any(is_error))
            && !vlie_parse_queries::queries::full_cst(self.test_db().db(), self.source_file(index))
                .cst()
                .children()
                .filter(|node| node.kind() == SyntaxKind::MODULE_DECL)
                .flat_map(|node| node.children_with_tokens())
                .filter_map(|element| element.into_token())
                .any(|token| token.text() == "module")
    }

    /// Whether the module-dependent check of what the file at `index` holds
    /// at `at` compares it with a file whose build module is unknown, or is
    /// unknown itself: each other file that declares the same top-level type,
    /// or every other file when it isn't about a type.
    fn compares_with_an_unknown_module(&self, index: usize, at: TextSize) -> bool {
        let known = |i: usize| self.files()[i].module_id.is_some();
        let root =
            vlie_parse_queries::queries::full_cst(self.test_db().db(), self.source_file(index))
                .cst();
        let compared = root
            .children()
            .find(|node| node.text_range().contains(at))
            .and_then(|node| Some((self.package(index), declared_name(&node)?)));
        (0..self.files().len())
            .filter(|&i| i != index)
            .filter(|&i| {
                compared.as_ref().is_none_or(|(package, name)| {
                    self.package(i) == *package && self.declares(i, name)
                })
            })
            .any(|i| known(i) != known(index))
    }

    /// The package the file at `index` declares, written with dots.
    fn package(&self, index: usize) -> Option<String> {
        let tree = vlie_item_tree::queries::item_tree(self.test_db().db(), self.source_file(index));
        let package = tree.package.as_ref()?;
        let segments: Vec<&str> = package.segments().iter().map(|s| s.as_str()).collect();
        Some(segments.join("."))
    }

    /// Whether the file at `index` declares a top-level type named `name`.
    fn declares(&self, index: usize, name: &str) -> bool {
        vlie_parse_queries::queries::full_cst(self.test_db().db(), self.source_file(index))
            .cst()
            .children()
            .any(|node| declared_name(&node).as_deref() == Some(name))
    }

    /// The index of the Java file and the offset in it of a recorded
    /// position, or `None` for one outside the files Vlie analyzes, such as in
    /// a `sourcepath/` file.
    fn recorded_position(&self, diagnostic: &VerdictDiagnostic) -> Option<(usize, TextSize)> {
        let index = self
            .files()
            .iter()
            .rposition(|file| file.first_line < diagnostic.line)?;
        let file = &self.files()[index];
        if file.language != Language::Java {
            return None;
        }
        // The end of the file is on the line after its last one.
        let mut lines = file.content.split_inclusive('\n');
        let mut start = 0;
        for _ in 0..diagnostic.line - file.first_line - 1 {
            start += lines.next()?.len();
        }
        let line = lines
            .next()
            .and_then(|line| line.lines().next())
            .unwrap_or_default();
        let offset = start + javac_column_offset(line, diagnostic.column);
        let offset = TextSize::from(u32::try_from(offset).ok()?);
        Some((index, offset))
    }

    /// Whether the construct javac reports at `at` has a part that is already
    /// reported, which leaves it an Error value: a recovery node or an
    /// unresolved name as a direct child, an Error on a label of a `switch`,
    /// or, for a declaration's body, an Error over the whole declaration.
    fn follows_a_reported_part(
        &self,
        file: SourceFile,
        at: TextSize,
        errors: &[&Diagnostic],
    ) -> bool {
        let root = vlie_parse_queries::queries::full_cst(self.test_db().db(), file).cst();
        let Some(token) = token_at_offset(&root, at).right_biased() else {
            return false;
        };
        let reported_whole =
            |node: &SyntaxNode| errors.iter().any(|d| d.range == written_range(node));
        // Tokens discarded inside an explicit recovery node have no value
        // for attribution. Only a recovery node whose syntax error is
        // actually reported can explain this missing diagnostic.
        if token.parent_ancestors().any(|node| {
            node.kind() == SyntaxKind::ERROR
                && errors.iter().any(|d| {
                    !follows_a_parse(d.kind.code()) && node.text_range().contains_range(d.range)
                })
        }) {
            return true;
        }
        let names_an_error = |node: &SyntaxNode| match node.kind() {
            SyntaxKind::ERROR => true,
            SyntaxKind::NAME_EXPR | SyntaxKind::FIELD_ACCESS_EXPR => holds_unresolved(node, errors),
            SyntaxKind::SWITCH_BODY => errors.iter().any(|d| {
                node.children()
                    .filter(|case| {
                        matches!(
                            case.kind(),
                            SyntaxKind::SWITCH_CASE | SyntaxKind::SWITCH_RULE
                        )
                    })
                    .filter_map(|case| case.children().next())
                    .any(|label| label.text_range().contains_range(d.range))
            }),
            _ => false,
        };
        // Every construct `at` starts counts, because `Foo` and `Foo::` start
        // together, and so does one whose own token `at` is on, because javac
        // reports an operation at its operator.
        token.parent_ancestors().any(|node| {
            if matches!(node.kind(), SyntaxKind::BLOCK) {
                let bounds_the_body = written_range(&node).start() == at
                    || node
                        .last_token()
                        .is_some_and(|t| t.text_range().start() == at);
                return bounds_the_body && node.parent().is_some_and(|d| reported_whole(&d));
            }
            if !holds_operands(node.kind()) {
                return false;
            }
            let starts_here = written_range(&node).start() == at
                || node
                    .children_with_tokens()
                    .filter_map(|child| child.into_token())
                    .any(|token| token.text_range().start() == at);
            let missing_qualified_name = matches!(
                node.kind(),
                SyntaxKind::IMPORT_DECL | SyntaxKind::IMPORT_MODULE_DECL | SyntaxKind::PACKAGE_DECL
            ) && !node
                .children()
                .any(|part| part.kind() == SyntaxKind::NAME_REF)
                && errors.iter().any(|error| {
                    error.kind == DiagnosticKind::JExpectedQualifiedName
                        && node.text_range().contains_range(error.range)
                });
            starts_here && (missing_qualified_name || node.children().any(|c| names_an_error(&c)))
        })
    }

    /// Whether a creation written immediately before javac's argument-list
    /// error has no type, and its missing type/name has already been reported.
    fn creation_type_missing(
        &self,
        file: SourceFile,
        at: TextSize,
        errors: &[&Diagnostic],
    ) -> bool {
        let root = vlie_parse_queries::queries::full_cst(self.test_db().db(), file).cst();
        let Some(token) = token_at_offset(&root, at).left_biased() else {
            return false;
        };
        let previous = std::iter::successors(Some(token), |token| token.prev_token())
            .find(|token| !token.kind().is_trivia() && token.text_range().end() <= at);
        previous
            .and_then(|token| {
                token
                    .parent_ancestors()
                    .find(|node| node.kind() == SyntaxKind::NEW_EXPR)
            })
            .is_some_and(|creation| {
                !creation.children().any(|child| {
                    matches!(
                        child.kind(),
                        SyntaxKind::CLASS_TYPE
                            | SyntaxKind::PRIMITIVE_TYPE
                            | SyntaxKind::ARRAY_TYPE
                            | SyntaxKind::VAR_TYPE
                            | SyntaxKind::ARG_LIST
                            | SyntaxKind::CLASS_BODY
                    )
                }) && errors.iter().any(|error| {
                    matches!(
                        error.kind,
                        DiagnosticKind::JExpectedType | DiagnosticKind::JExpectedIdent
                    ) && creation.text_range().contains_range(error.range)
                })
            })
    }

    /// A record component's generic modifier check at its name repeats the
    /// dedicated component modifier diagnostic already reported on that component.
    fn reported_record_component_modifier(
        &self,
        file: SourceFile,
        at: TextSize,
        errors: &[&Diagnostic],
    ) -> bool {
        self.enclosing(file, at, SyntaxKind::RECORD_COMPONENT)
            .is_some_and(|component| {
                component.children().any(|node| {
                    node.kind() == SyntaxKind::NAME && written_range(&node).start() == at
                }) && errors.iter().any(|error| {
                    error.kind == DiagnosticKind::JRecordComponentModifier
                        && component.text_range().contains_range(error.range)
                        && error.range.end() <= at
                })
            })
    }

    /// javac reads a variable declaration with the illegal type name
    /// `record` as a record header. Only its spurious component-list errors
    /// at the variable's initializer separator or after its array dimensions
    /// repeat the restricted type diagnostic already reported for the header.
    fn reported_restricted_record_header(
        &self,
        file: SourceFile,
        at: TextSize,
        key: &str,
        errors: &[&Diagnostic],
    ) -> bool {
        let root = vlie_parse_queries::queries::full_cst(self.test_db().db(), file).cst();
        if key == "compiler.err.illegal.start.of.type" {
            // The restricted-type finding records javac's first missing
            // `(` at the end of the variable name. A subsequent error
            // exactly at its initializer separator is the same malformed
            // record-header recovery, independently of trivia ownership.
            let text = root.text().to_string();
            let at = usize::from(at);
            return text.get(at..).is_some_and(|tail| tail.starts_with('='))
                && errors
                    .iter()
                    .filter(|error| error.kind == DiagnosticKind::JRestrictedTypeNotAllowed)
                    .any(|error| {
                        // The analyzer sets this alternate position only
                        // after proving the type is `record` in a variable
                        // declaration (`record_header_end`).
                        let reported = error.reported_at();
                        reported > error.range.end()
                            && error.args.first().is_some_and(|name| name == "record")
                            && text
                                .get(usize::from(reported)..at)
                                .is_some_and(|gap| gap.chars().all(char::is_whitespace))
                    });
        }
        let Some(token) = token_at_offset(&root, at).right_biased() else {
            return false;
        };
        let anchor = std::iter::successors(Some(token), |token| token.prev_token())
            .find(|token| !token.kind().is_trivia() && token.text_range().end() <= at)
            .filter(|token| {
                token.kind() == SyntaxKind::R_BRACKET
                    && token
                        .parent()
                        .is_some_and(|node| node.kind() == SyntaxKind::DIMENSIONS)
            });
        anchor
            .and_then(|token| {
                token.parent_ancestors().find(|node| {
                    matches!(
                        node.kind(),
                        SyntaxKind::FIELD_DECL | SyntaxKind::LOCAL_VAR_DECL
                    )
                })
            })
            .is_some_and(|declaration| {
                declaration.children().any(|ty| {
                    ty.kind() == SyntaxKind::CLASS_TYPE
                        && ty.text().to_string().trim() == "record"
                        && errors.iter().any(|error| {
                            error.kind == DiagnosticKind::JRestrictedTypeNotAllowed
                                && ty.text_range().contains_range(error.range)
                        })
                })
            })
    }

    /// javac's modern record-header lookahead also runs on older source
    /// releases. A declared class named `record` is a valid field/local type
    /// there, for which Vlie reports its future-restricted-name warning.
    fn uses_record_as_a_type_before_records(
        &self,
        file: SourceFile,
        at: TextSize,
        reported: &[Diagnostic],
    ) -> bool {
        let db = self.test_db().db();
        let target = vlie_salsa::resolve_target_versions(db, file.file_id(db));
        if target.java.0 >= 16
            || !reported.iter().any(|diagnostic| {
                diagnostic.kind == DiagnosticKind::FutureRestrictedTypeName
                    && diagnostic.range.start() == at
            })
        {
            return false;
        }
        let root = vlie_parse_queries::queries::full_cst(db, file).cst();
        self.enclosing(file, at, SyntaxKind::CLASS_TYPE)
            .is_some_and(|ty| {
                written_range(&ty).start() == at
                    && ty.text().to_string().trim() == "record"
                    && ty.parent().is_some_and(|declaration| {
                        matches!(
                            declaration.kind(),
                            SyntaxKind::FIELD_DECL | SyntaxKind::LOCAL_VAR_DECL
                        )
                    })
                    && root.children().any(|declaration| {
                        declaration.kind() == SyntaxKind::CLASS_DECL
                            && declared_name(&declaration).as_deref() == Some("record")
                    })
            })
    }

    /// Whether the innermost function body around `at` holds a recovery node.
    fn lies_in_a_recovered_body(&self, file: SourceFile, at: TextSize) -> bool {
        let db = self.test_db().db();
        file_functions(db, file)
            .into_iter()
            .filter_map(|func| {
                let body = function_body(db, func);
                let body_base = vlie_hir_queries::body_base_offset(db, func);
                Some((body_range(&body, body_base)?, body))
            })
            .filter(|(range, _)| range.contains_inclusive(at))
            .min_by_key(|(range, _)| range.len())
            .is_some_and(|(_, body)| {
                body.body
                    .exprs
                    .iter()
                    .any(|(_, expr)| matches!(expr, Expr::Missing))
            })
    }
}

/// The name of the type `node` declares, `None` for any other node.
fn declared_name(node: &SyntaxNode) -> Option<String> {
    let is_type = matches!(
        node.kind(),
        SyntaxKind::CLASS_DECL
            | SyntaxKind::INTERFACE_DECL
            | SyntaxKind::ENUM_DECL
            | SyntaxKind::RECORD_DECL
            | SyntaxKind::ANNOTATION_DECL
    );
    let name = node
        .children()
        .find(|child| is_type && child.kind() == SyntaxKind::NAME)?;
    Some(name.text().to_string().trim().to_string())
}

/// The type the class or interface `declaration` of `file` declares.
fn declared_type<'db>(
    db: &'db dyn vlie_salsa::Db,
    file: SourceFile,
    declaration: &SyntaxNode,
) -> Option<Type<'db>> {
    let from = file.file_id(db);
    let mut path: Vec<String> = declaration
        .ancestors()
        .filter_map(|node| declared_name(&node))
        .collect();
    let outermost = path.pop()?;
    let package = vlie_item_tree::queries::item_tree(db, file)
        .package
        .as_ref()
        .map(|p| {
            p.segments()
                .iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(".")
        })
        .unwrap_or_default();
    let view = vlie_declaration_index::ClassViewKey::of_file(db, from);
    let mut base = vlie_declaration_index::resolve_type_id_from(db, from, &package, &outermost)?;
    while let Some(name) = path.pop() {
        base = vlie_declaration_index::declared_nested_type_id_in(db, view, base, &name)?;
    }
    Some(Type::new(
        db,
        TypeKind::Applied {
            base,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    ))
}

/// Whether an Error for an unresolved name lies in `node`.
fn holds_unresolved(node: &SyntaxNode, errors: &[&Diagnostic]) -> bool {
    errors
        .iter()
        .any(|d| d.kind.is_unresolved_name() && node.text_range().contains_range(d.range))
}

fn is_supertype_clause(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::SUPER_CLASS | SyntaxKind::EXTENDS_LIST | SyntaxKind::IMPLEMENTS_LIST
    )
}

/// Whether a node of `kind` is read as a whole from its operands, unlike a
/// file or a body, whose parts are independent of each other.
fn holds_operands(kind: SyntaxKind) -> bool {
    !matches!(
        kind,
        SyntaxKind::SOURCE_FILE
            | SyntaxKind::CLASS_BODY
            | SyntaxKind::ENUM_BODY
            | SyntaxKind::SWITCH_BODY
    )
}

/// Whether javac reports `code` only once it has parsed the file, which it
/// then reads as recovery left it. A code that states no stage has its
/// emitter's, which for a code of the lexical and syntax themes is the lexer
/// or the parser.
fn follows_a_parse(code: &str) -> bool {
    DiagnosticKind::from_code(code).is_some_and(|kind| match kind.javac_stage() {
        Some(stage) => !matches!(
            stage,
            JavacStage::Options | JavacStage::Lexer | JavacStage::Parser | JavacStage::Syntax
        ),
        None => !code.starts_with("J00") && !code.starts_with("J01"),
    })
}

/// The range of `node` without the whitespace and comments around it, which
/// is where a diagnostic on the node stands.
fn written_range(node: &SyntaxNode) -> TextRange {
    // A node whose first or last child is empty, such as a modifier list or a
    // recovery node, has no `first_token` or `last_token`.
    let mut written = node
        .descendants_with_tokens()
        .filter_map(|element| element.into_token())
        .filter(|token: &SyntaxToken| !token.kind().is_trivia())
        .map(|token| token.text_range());
    match written.next() {
        Some(first) => first.cover(written.last().unwrap_or(first)),
        None => node.text_range(),
    }
}

fn body_range(body: &BodyWithSourceMap<'_>, body_base: TextSize) -> Option<TextRange> {
    let root = body.body.body_expr?;
    let pointer = body.source_map.expr_source(root)?.as_ref()?;
    Some(pointer.file_range(body_base))
}

#[cfg(test)]
mod tests {
    use rowan::{TextRange, TextSize};
    use vlie_fixtures::Verdict;

    use super::*;

    /// The requirement that withholds `code` where javac reports an error at
    /// `line` and `column` of `source`, whose last file has the Error
    /// `reported` over the text it is given with.
    fn withheld(
        source: &str,
        (line, column): (usize, usize),
        code: &str,
        reported: Option<(DiagnosticKind, &str)>,
    ) -> Option<&'static str> {
        let gold = GoldWriter::try_new(source, "Fixture.java", Language::Java)
            .map_err(|e| e.message)
            .unwrap();
        let mut files = vec![Vec::new(); gold.files().len()];
        let last = files.len() - 1;
        if let Some((kind, text)) = reported {
            let start = gold.files()[last].content.find(text).unwrap();
            let start = TextSize::from(u32::try_from(start).unwrap());
            files[last].push(Diagnostic::new(
                kind,
                TextRange::at(start, TextSize::of(text)),
            ));
        }
        let recorded = format!("javac 25 reject h=00 compiler.err.any@{line}:{column}");
        let verdict = Verdict::parse(&recorded).unwrap();
        gold.withholding_requirement(&verdict.diagnostics[0], &[code.to_string()], &files)
    }

    #[test]
    fn reachability_is_withheld_only_in_the_body_with_a_recovery_node() {
        let source = "class A {\n    void a() { int x = ; return; x = 1; }\n    \
                      void b() { return; b(); }\n}\n";
        assert_eq!(withheld(source, (2, 33), "J20001", None), Some("REQ-2723"));
        assert_eq!(withheld(source, (3, 24), "J20001", None), None);
        // The requirement names the reachability codes alone.
        assert_eq!(withheld(source, (2, 33), "J08001", None), None);
    }

    #[test]
    fn an_error_at_a_construct_without_its_operand_is_withheld() {
        let source = "class A {\n    Runnable a = A::;\n    Runnable b = A::c;\n}\n";
        assert_eq!(withheld(source, (2, 18), "J11012", None), Some("REQ-5352"));
        assert_eq!(withheld(source, (3, 18), "J11012", None), None);
        // javac's parser reports its own errors whatever recovery leaves.
        assert_eq!(withheld(source, (2, 18), "J01008", None), None);
    }

    #[test]
    fn an_error_at_a_reported_name_is_withheld() {
        let source = "class A {\n    int a = b.c;\n}\n";
        let unresolved = Some((DiagnosticKind::UnresolvedName, "b"));
        assert_eq!(
            withheld(source, (2, 14), "J15031", unresolved),
            Some("REQ-5352")
        );
        assert_eq!(withheld(source, (2, 14), "J15031", None), None);
        // A name with an Error that leaves its value hides nothing.
        let private = Some((DiagnosticKind::InaccessibleMember, "b"));
        assert_eq!(withheld(source, (2, 14), "J15031", private), None);
    }

    /// An error javac has because a descriptor declares no module is
    /// withheld, and one of a descriptor that declares its module isn't,
    /// whatever else is reported there.
    #[test]
    fn an_error_of_a_descriptor_is_withheld_only_without_its_module() {
        let header = "// ===== file: module-info.java =====\n";
        let missing = format!("{header}import java.util.List;\n");
        let reported = Some((DiagnosticKind::UnresolvedImport, "List"));
        assert_eq!(
            withheld(&missing, (0, 0), "J04005", reported),
            Some("REQ-5352")
        );
        assert_eq!(
            withheld(&missing, (2, 1), "J25006", reported),
            Some("REQ-5352")
        );
        assert_eq!(withheld(&missing, (0, 0), "J04005", None), None);
        let open = format!("{header}open com.example\n");
        let reported = Some((DiagnosticKind::JUnexpectedInDeclaration, "com"));
        assert_eq!(
            withheld(&open, (0, 0), "J04005", reported),
            Some("REQ-5352")
        );

        let declared = format!("{header}module m {{\n    requires absent;\n}}\n");
        let reported = Some((DiagnosticKind::ModuleNotFound, "absent"));
        assert_eq!(withheld(&declared, (0, 0), "J04005", reported), None);
        assert_eq!(withheld(&declared, (2, 1), "J25006", reported), None);
    }

    /// Each check that a requirement keeps from an unknown type is withheld
    /// where the type is reported, and only there.
    #[test]
    fn a_check_of_an_unresolved_type_is_withheld() {
        let missing = Some((DiagnosticKind::UnresolvedTypeRef, "Missing"));
        let class = "class A extends Missing implements Runnable {}\n";
        assert_eq!(withheld(class, (1, 1), "J13008", missing), Some("REQ-6846"));
        assert_eq!(withheld(class, (1, 1), "J13010", missing), Some("REQ-4759"));
        assert_eq!(withheld(class, (1, 1), "J13008", None), None);

        // Another switch, over a hierarchy that is complete, still answers.
        let other = "class T { void f(R r) { switch (r) { case B b -> {} } } }\n\
                     sealed interface R permits B, C {}\nfinal class B implements R {}\n\
                     final class C implements R {}\nsealed interface S permits Missing {}\n";
        assert_eq!(withheld(other, (1, 25), "J22002", missing), None);

        let sealed = "class T { void f(S s) { switch (s) { case A a -> {} } } }\n\
                      final class A implements S {}\nsealed interface S permits A, Missing {}\n";
        assert_eq!(
            withheld(sealed, (1, 25), "J22002", missing),
            Some("REQ-5053")
        );
        assert_eq!(withheld(sealed, (1, 25), "J22002", None), None);

        // A nested switch is judged by its own selector.
        let nested = "class T { void f(S s, Runnable r) { switch (s) { default -> \
                      { switch (r) { case A a -> {} } } } } }\n\
                      final class A implements S {}\nsealed interface S permits A, Missing {}\n";
        assert_eq!(
            withheld(nested, (1, 37), "J22002", missing),
            Some("REQ-5053")
        );
        assert_eq!(withheld(nested, (1, 63), "J22002", missing), None);

        let call = "class A { void f() { try { g(); } catch (java.io.IOException e) {} } }\n";
        let unresolved = Some((DiagnosticKind::UnresolvedMethod, "g()"));
        assert_eq!(
            withheld(call, (1, 35), "J23003", unresolved),
            Some("REQ-5105")
        );
        assert_eq!(withheld(call, (1, 35), "J23003", None), None);
    }

    /// An unresolved documentation reference is withheld where an import or a
    /// supertype could hold what it names.
    #[test]
    fn a_documentation_reference_is_withheld_beside_an_unresolved_scope() {
        let import = "import p.Gone;\n/** {@link Gone} */\nclass A { q.R r; }\n";
        let unresolved = Some((DiagnosticKind::UnresolvedImport, "import p.Gone;"));
        assert_eq!(
            withheld(import, (2, 12), "J28023", unresolved),
            Some("REQ-9650")
        );
        assert_eq!(withheld(import, (2, 12), "J28023", None), None);
        let member = Some((DiagnosticKind::UnresolvedTypeRef, "R r"));
        assert_eq!(withheld(import, (2, 12), "J28023", member), None);
        let superclass = "/** {@link #run} */\nclass A extends Gone {}\n";
        let missing = Some((DiagnosticKind::UnresolvedTypeRef, "Gone"));
        assert_eq!(
            withheld(superclass, (1, 12), "J28023", missing),
            Some("REQ-9650")
        );
    }

    #[test]
    fn a_module_dependent_error_is_withheld_when_a_module_is_unknown() {
        let first = "// ===== file: a/A.java =====\n// MODULE: :app\nclass A {}\n";
        let second = "// ===== file: b/A.java =====\n";
        let unknown = format!("{first}{second}class A {{}}\n");
        assert_eq!(withheld(&unknown, (5, 1), "J05001", None), Some("REQ-1112"));
        assert_eq!(withheld(&unknown, (5, 1), "J05002", None), Some("REQ-1112"));
        assert_eq!(withheld(&unknown, (5, 1), "J08001", None), None);
        let known = format!("{first}{second}// MODULE: :lib\nclass A {{}}\n");
        assert_eq!(withheld(&known, (6, 1), "J05001", None), None);
        // The file without a module declares another type, so the two that
        // clash are both known.
        let third = "// ===== file: c/C.java =====\nclass C {}\n";
        let clash = format!("{known}{third}");
        assert_eq!(withheld(&clash, (6, 1), "J05001", None), None);
    }

    #[test]
    fn an_unresolved_name_is_withheld_under_an_incomplete_class_path() {
        let body = "class A { Missing a; }\n";
        let incomplete = format!("//! workspace-classpath: incomplete\n{body}");
        assert_eq!(
            withheld(&incomplete, (2, 11), "J06007", None),
            Some("REQ-1113")
        );
        assert_eq!(withheld(&incomplete, (2, 11), "J08001", None), None);
        assert_eq!(withheld(body, (1, 11), "J06007", None), None);
    }

    /// Vlie reports nothing in a file it doesn't analyze, so no requirement
    /// withholds an error recorded there.
    #[test]
    fn an_error_outside_the_analyzed_files_is_not_withheld() {
        let source = "//! workspace-classpath: incomplete\n// ===== file: A.java =====\n\
                      class A { Missing a; }\n// ===== file: sourcepath/B.java =====\n\
                      class B { Missing b; }\n";
        assert_eq!(withheld(source, (3, 11), "J06007", None), Some("REQ-1113"));
        assert_eq!(withheld(source, (5, 11), "J06007", None), None);
    }

    #[test]
    fn an_illegal_character_is_withheld_where_it_is_undecodable() {
        let source = "class A { int a = 1 \u{fffd}; }\n";
        let undecodable = Some((DiagnosticKind::IllegalCharForEncoding, "\u{fffd}"));
        assert_eq!(
            withheld(source, (1, 21), "J00001", undecodable),
            Some("REQ-4076")
        );
        assert_eq!(withheld(source, (1, 21), "J00001", None), None);
    }
}
