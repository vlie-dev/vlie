// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J28019 to J28022 — the missing documentation javac's `-Xdoclint`
//! reports (SPC-1828): a declaration with no documentation comment, a
//! class whose default constructor has none, a comment whose tags have no
//! main description before them, and a parameter no `@param` documents.
//!
//! javac reads the declarations [`documented_declarations`] lists. A method
//! that overrides another inherits its documentation, so none of the four is
//! reported for it. A `///` Markdown comment (JEP 467) is read the same way as
//! a `/** */` comment. The `reference` group, J28023 to J28033, is
//! `references::DocReferenceCheck`'s.

use rowan::{TextRange, TextSize};
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_parse_queries::doc_comment::{
    AttachedComment, DocComment, DocTag, attached_comment, documented_declarations,
    is_anonymous_class_body,
};
use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_salsa::TypeId;
use vlie_syntax_kind::SyntaxKind;

mod references;
pub use references::DocReferenceCheck;

use vlie_analysis_semantic_context::semantic::common::{declared_class, java_declared_methods};
use vlie_analysis_semantic_context::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

use vlie_analysis_semantic_context::semantic::{anonymous_class_at, anonymous_class_position};

/// The documentation javac's `-Xdoclint` asks for and finds missing.
pub struct MissingDocumentationCheck;

const CODES: &[DiagnosticKind] = &[
    DiagnosticKind::DocMissingComment,
    DiagnosticKind::DocDefaultConstructor,
    DiagnosticKind::DocEmptyMainDescription,
    DiagnosticKind::DocMissingParam,
];

impl SemanticCheck for MissingDocumentationCheck {
    fn name(&self) -> &'static str {
        "MissingDocumentationCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        CODES
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(MissingDocumentationVisitor)
    }
}

struct MissingDocumentationVisitor;

impl SemanticVisitor for MissingDocumentationVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::SOURCE_FILE]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let enabled: Vec<DiagnosticKind> = CODES
            .iter()
            .copied()
            .filter(|kind| cx.check_enabled(*kind))
            .collect();
        if enabled.is_empty() {
            return;
        }
        for kind in &enabled {
            vlie_runtime::counters::record_check(*kind);
        }
        let path = cx.file().path(cx.db()).to_string();
        let package_info = path.rsplit('/').next() == Some("package-info.java");
        let mut reader = Reader {
            cx,
            out: Vec::new(),
            overrides_cache: FxHashMap::default(),
        };
        for decl in documented_declarations(node) {
            reader.declaration(&decl, package_info);
        }
        out.extend(reader.out.into_iter().filter(|d| enabled.contains(&d.kind)));
    }
}

struct Reader<'a, 'db> {
    cx: &'a SemanticContext<'db>,
    out: Vec<Diagnostic>,
    /// Cached override results per declaring class (`member_index -> overrides`).
    overrides_cache: FxHashMap<TypeId<'db>, Option<FxHashMap<u32, bool>>>,
}

fn token_named(node: &SyntaxNode, kinds: &[SyntaxKind], text: Option<&str>) -> Option<SyntaxToken> {
    node.children_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| kinds.contains(&t.kind()) && text.is_none_or(|text| t.text() == text))
}

fn name_range(node: &SyntaxNode) -> Option<TextRange> {
    let name = node.children().find(|c| c.kind() == SyntaxKind::NAME)?;
    name.descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)
        .map(|t| t.text_range())
}

fn name_text(node: &SyntaxNode) -> Option<SmolStr> {
    let name = node.children().find(|c| c.kind() == SyntaxKind::NAME)?;
    name.descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)
        .map(|t| SmolStr::new(t.text()))
}

/// The names declared by the `TYPE_PARAM`s of `decl`'s own type parameter
/// list.
fn type_parameters(decl: &SyntaxNode) -> Vec<SmolStr> {
    decl.children()
        .filter(|c| c.kind() == SyntaxKind::TYPE_PARAM_LIST)
        .flat_map(|list| list.children())
        .filter(|c| c.kind() == SyntaxKind::TYPE_PARAM)
        .filter_map(|p| name_text(&p))
        .collect()
}

/// The parameters of `decl`'s own parameter list, or a record's components.
fn parameters(decl: &SyntaxNode) -> Vec<SyntaxNode> {
    decl.children()
        .filter(|c| c.kind() == SyntaxKind::PARAM_LIST)
        .flat_map(|list| list.children())
        .filter(|c| matches!(c.kind(), SyntaxKind::PARAM | SyntaxKind::RECORD_COMPONENT))
        .collect()
}

/// The type declaration whose body holds `member`, or `None` for an
/// anonymous class's or an enum constant's body.
fn enclosing_type(member: &SyntaxNode) -> Option<SyntaxNode> {
    let body = member.parent()?;
    let owner = body.parent()?;
    matches!(
        owner.kind(),
        SyntaxKind::CLASS_DECL
            | SyntaxKind::INTERFACE_DECL
            | SyntaxKind::ENUM_DECL
            | SyntaxKind::RECORD_DECL
            | SyntaxKind::ANNOTATION_DECL
    )
    .then_some(owner)
}

impl<'db> Reader<'_, 'db> {
    fn report(&mut self, kind: DiagnosticKind, range: TextRange) {
        self.out.push(Diagnostic::new(kind, range));
    }

    /// Resolves the declaring class `TypeId` for a type declaration, a
    /// compact source file's implicit class, or an anonymous / enum-constant
    /// body.
    fn resolve_owner(&self, owner: &SyntaxNode) -> Option<TypeId<'db>> {
        let db = self.cx.db();
        // A named type declared inside an anonymous class or enum constant body
        // belongs to that enclosing anonymous class in HIR, not to the file's
        // top-level item tree.
        let mut nested_names: Vec<SmolStr> = Vec::new();
        let mut cursor = Some(owner.clone());
        while let Some(node) = cursor {
            match node.kind() {
                SyntaxKind::NEW_EXPR | SyntaxKind::ENUM_CONSTANT => {
                    let at = anonymous_class_position(&node)?;
                    let mut tid = anonymous_class_at(self.cx, at)?.class;
                    for name in nested_names.into_iter().rev() {
                        tid = vlie_hir_queries::local_or_anon_member_type(db, tid, name.as_str())?;
                    }
                    return Some(tid);
                }
                SyntaxKind::CLASS_DECL
                    if vlie_analysis_declarations_java::is_implicit_class(&node) =>
                {
                    if nested_names.is_empty() {
                        return self.cx.class_at(&self.cx.import_map(), owner);
                    }
                    break;
                }
                SyntaxKind::CLASS_DECL
                | SyntaxKind::INTERFACE_DECL
                | SyntaxKind::ENUM_DECL
                | SyntaxKind::RECORD_DECL
                | SyntaxKind::ANNOTATION_DECL => {
                    nested_names.push(name_text(&node)?);
                }
                _ => {}
            }
            cursor = node.parent();
        }
        declared_class(self.cx, owner)
    }

    /// Resolves `method`'s declaring class and member index within that class,
    /// for named types (including those nested in anonymous or enum-constant
    /// bodies) and anonymous / enum-constant bodies themselves.
    fn method_owner_and_index(&mut self, method: &SyntaxNode) -> Option<(TypeId<'db>, u32)> {
        let owner = method.parent()?.parent()?;
        let tid = self.resolve_owner(&owner)?;
        let (index, _, _) = java_declared_methods(self.cx, tid, &owner)?
            .into_iter()
            .find(|(_, _, syntax)| syntax == method)?;
        Some((tid, index))
    }

    /// Whether `method` overrides a method of a supertype (JLS 8.4.8.1): it is
    /// neither static nor private, and the shared override resolution
    /// (`vlie_inference_bodies::overridden_methods`, comparing erased parameter types as
    /// members of the declaring class) finds at least one overridden method.
    /// When `Object`, the supertype closure, or a signature cannot be read,
    /// errs towards an override so no false positive is reported.
    fn overrides(&mut self, method: &SyntaxNode) -> bool {
        let non_overriding = method
            .children()
            .find(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
            .into_iter()
            .flat_map(|m| m.children_with_tokens())
            .any(|t| matches!(t.kind(), SyntaxKind::STATIC_KW | SyntaxKind::PRIVATE_KW));
        if non_overriding {
            return false;
        }
        let db = self.cx.db();
        if vlie_declaration_index::resolve_type_id_in_view(
            db,
            self.cx.view(),
            "java.lang",
            "Object",
        )
        .is_none()
        {
            return true;
        }
        let Some((tid, index)) = self.method_owner_and_index(method) else {
            return true;
        };
        let file_id = self.cx.file().file_id(db);
        let overridden = self.overrides_cache.entry(tid).or_insert_with(|| {
            vlie_inference_bodies::overridden_methods(db, file_id, tid)
                .map(|map| map.into_iter().map(|(k, v)| (k, !v.is_empty())).collect())
        });
        overridden
            .as_ref()
            .and_then(|map| map.get(&index).copied())
            .unwrap_or(true)
    }

    /// Reads an attached `/** */` comment or run of `///` lines, or returns
    /// `None` when it doesn't parse.
    fn comment(attached: &AttachedComment) -> Option<(DocComment, &SyntaxToken)> {
        let token = attached.first_token();
        Some((attached.parse()?, token))
    }

    fn declaration(&mut self, decl: &SyntaxNode, package_info: bool) {
        if is_anonymous_class_body(decl) {
            // An anonymous class has only its default constructor.
            if let Some(brace) = token_named(decl, &[SyntaxKind::L_BRACE], None) {
                self.report(DiagnosticKind::DocDefaultConstructor, brace.text_range());
            }
            return;
        }
        let attached = attached_comment(decl);
        match decl.kind() {
            SyntaxKind::CLASS_DECL => self.type_declaration(
                decl,
                token_named(decl, &[SyntaxKind::CLASS_KW], None),
                attached,
            ),
            SyntaxKind::INTERFACE_DECL | SyntaxKind::ANNOTATION_DECL => self.type_declaration(
                decl,
                token_named(decl, &[SyntaxKind::INTERFACE_KW], None),
                attached,
            ),
            SyntaxKind::ENUM_DECL => self.type_declaration(
                decl,
                token_named(decl, &[SyntaxKind::ENUM_KW], None),
                attached,
            ),
            SyntaxKind::RECORD_DECL => self.type_declaration(
                decl,
                token_named(decl, &[SyntaxKind::IDENT], Some("record")),
                attached,
            ),
            SyntaxKind::METHOD_DECL | SyntaxKind::CONSTRUCTOR_DECL => {
                self.executable(decl, attached);
            }
            SyntaxKind::FIELD_DECL => {
                // javac suppresses `dc.missing.comment` on a record's fields,
                // while still checking an attached comment's main description.
                let names: Vec<TextRange> =
                    if enclosing_type(decl).is_some_and(|t| t.kind() == SyntaxKind::RECORD_DECL) {
                        Vec::new()
                    } else {
                        decl.children()
                            .filter(|c| c.kind() == SyntaxKind::DECLARATOR)
                            .filter_map(|d| name_range(&d))
                            .collect()
                    };
                self.plain(names, attached);
            }
            SyntaxKind::ENUM_CONSTANT => {
                let names = name_range(decl).into_iter().collect();
                self.plain(names, attached);
            }
            SyntaxKind::MODULE_DECL => {
                let at = token_named(decl, &[SyntaxKind::IDENT], Some("open"))
                    .or_else(|| token_named(decl, &[SyntaxKind::IDENT], Some("module")));
                self.plain(at.map(|t| t.text_range()).into_iter().collect(), attached);
            }
            // javac expects a package's comment in `package-info.java` alone.
            SyntaxKind::PACKAGE_DECL if package_info => {
                let at = token_named(decl, &[SyntaxKind::PACKAGE_KW], None);
                self.plain(at.map(|t| t.text_range()).into_iter().collect(), attached);
            }
            _ => {}
        }
    }

    /// A declaration with nothing to document but itself, reported at each
    /// of `names` when it has no comment.
    fn plain(&mut self, names: Vec<TextRange>, attached: Option<AttachedComment>) {
        match attached {
            None => {
                for name in names {
                    self.report(DiagnosticKind::DocMissingComment, name);
                }
            }
            Some(attached) => {
                if let Some((comment, token)) = Self::comment(&attached) {
                    self.main_description(&comment, token);
                }
            }
        }
    }

    fn type_declaration(
        &mut self,
        decl: &SyntaxNode,
        keyword: Option<SyntaxToken>,
        attached: Option<AttachedComment>,
    ) {
        // A compact source file's implicit class has no keyword, and javac
        // asks no documentation of it.
        let Some(at) = keyword.map(|t| t.text_range()) else {
            return;
        };
        if decl.kind() == SyntaxKind::CLASS_DECL
            && !decl
                .children()
                .filter(|c| c.kind() == SyntaxKind::CLASS_BODY)
                .flat_map(|b| b.children())
                .any(|m| m.kind() == SyntaxKind::CONSTRUCTOR_DECL)
        {
            self.report(DiagnosticKind::DocDefaultConstructor, at);
        }
        match attached {
            None => self.report(DiagnosticKind::DocMissingComment, at),
            Some(attached) => {
                let Some((comment, token)) = Self::comment(&attached) else {
                    return;
                };
                if !self.main_description(&comment, token) {
                    return;
                }
                let mut expected: Vec<(bool, SmolStr)> = type_parameters(decl)
                    .into_iter()
                    .map(|name| (true, name))
                    .collect();
                if decl.kind() == SyntaxKind::RECORD_DECL {
                    expected.extend(
                        parameters(decl)
                            .iter()
                            .filter_map(|p| Some((false, name_text(p)?))),
                    );
                }
                self.params(&comment, expected, at);
            }
        }
    }

    fn executable(&mut self, decl: &SyntaxNode, attached: Option<AttachedComment>) {
        let Some(at) = name_range(decl) else {
            return;
        };
        if decl.kind() == SyntaxKind::METHOD_DECL && self.overrides(decl) {
            return;
        }
        match attached {
            None => self.report(DiagnosticKind::DocMissingComment, at),
            Some(attached) => {
                let Some((comment, token)) = Self::comment(&attached) else {
                    return;
                };
                if !self.main_description(&comment, token) {
                    return;
                }
                let canonical = decl.kind() == SyntaxKind::CONSTRUCTOR_DECL
                    && enclosing_type(decl).is_some_and(|t| {
                        t.kind() == SyntaxKind::RECORD_DECL
                            && vlie_analysis_declarations_java::class_kind::record_constructor_matches_components(
                                self.cx, &t, decl,
                            )
                    });
                if canonical {
                    return;
                }
                let mut expected: Vec<(bool, SmolStr)> = type_parameters(decl)
                    .into_iter()
                    .map(|name| (true, name))
                    .collect();
                expected.extend(
                    parameters(decl)
                        .iter()
                        .filter_map(|p| Some((false, name_text(p)?))),
                );
                self.params(&comment, expected, at);
            }
        }
    }

    /// Reports a comment whose block tags have no main description before
    /// them, unless one is `@deprecated`, and says whether javac goes on to
    /// check its tags: it stops at a comment with no content at all.
    fn main_description(&mut self, comment: &DocComment, token: &SyntaxToken) -> bool {
        if comment.has_main_description() {
            return true;
        }
        let tags = comment.doc_tags();
        let Some((_, first)) = tags.first() else {
            return false;
        };
        if !tags.iter().any(|(t, _)| *t == DocTag::Deprecated) {
            let start = token.text_range().start() + *first;
            self.report(
                DiagnosticKind::DocEmptyMainDescription,
                TextRange::at(start, TextSize::from(1)),
            );
        }
        true
    }

    /// Reports each of `expected`, a type parameter or a parameter, that no
    /// `@param` names, unless the comment inherits its documentation.
    fn params(&mut self, comment: &DocComment, expected: Vec<(bool, SmolStr)>, at: TextRange) {
        if comment.inherits_doc() {
            return;
        }
        let documented: FxHashSet<_> = comment
            .doc_tags()
            .into_iter()
            .filter_map(|(tag, _)| match tag {
                DocTag::Param {
                    type_parameter,
                    name,
                } => Some((type_parameter, name)),
                _ => None,
            })
            .collect();
        for param in expected {
            if !documented.contains(&param) {
                let (type_parameter, name) = param;
                let shown = if type_parameter {
                    smol_str::format_smolstr!("<{name}>")
                } else {
                    name
                };
                self.out.push(Diagnostic::with_args(
                    DiagnosticKind::DocMissingParam,
                    at,
                    [shown],
                ));
            }
        }
    }
}
