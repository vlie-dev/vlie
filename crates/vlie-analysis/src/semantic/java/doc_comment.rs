// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J28019 to J28022 — the missing documentation javac's `-Xdoclint`
//! reports (SPC-1828): a declaration with no documentation comment, a
//! class whose default constructor has none, a comment whose tags have no
//! main description before them, and a parameter no `@param` documents.
//!
//! javac reads the declarations [`documented_declarations`] lists. A method
//! that overrides another inherits its documentation, so none of the four is
//! reported for it. A `///` Markdown comment counts as a comment, and its
//! content isn't read yet.

use rowan::{TextRange, TextSize};
use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, SyntaxKind};
use vlie_parser::doc_comment::{
    AttachedComment, DocComment, DocTag, attached_comment, documented_declarations,
    is_anonymous_class_body,
};
use vlie_parser::{SyntaxNode, SyntaxToken};
use vlie_salsa::TypeId;

use crate::semantic::common::{class_item_of, qualified_class_ref};
use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

use super::inheritance::{AnonymousClass, anonymous_class_position, anonymous_classes};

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
            vlie_common::counters::record_check(*kind);
        }
        let path = cx.file().path(cx.db()).to_string();
        let package_info = path.rsplit('/').next() == Some("package-info.java");
        let mut reader = Reader {
            cx,
            out: Vec::new(),
            read: Vec::new(),
            overrides_cache: FxHashMap::default(),
            anonymous: None,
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
    /// The comments already read for one declaration, which the variables
    /// of a field declaration share.
    read: Vec<SyntaxToken>,
    /// Cached override results per declaring class (`member_index -> overrides`).
    overrides_cache: FxHashMap<TypeId<'db>, Option<FxHashMap<u32, bool>>>,
    /// Lazily collected anonymous classes (including enum constant bodies) in this file.
    anonymous: Option<Vec<AnonymousClass<'db>>>,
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

/// The keyword that starts a type declaration, where javac reports it.
fn type_keyword(decl: &SyntaxNode) -> Option<TextRange> {
    let token = match decl.kind() {
        SyntaxKind::CLASS_DECL => token_named(decl, &[SyntaxKind::CLASS_KW], None),
        SyntaxKind::INTERFACE_DECL => token_named(decl, &[SyntaxKind::INTERFACE_KW], None),
        SyntaxKind::ENUM_DECL => token_named(decl, &[SyntaxKind::ENUM_KW], None),
        SyntaxKind::RECORD_DECL => token_named(decl, &[SyntaxKind::IDENT], Some("record")),
        SyntaxKind::ANNOTATION_DECL => token_named(decl, &[SyntaxKind::AT], None),
        _ => None,
    };
    token.map(|t| t.text_range())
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

/// A parameter's type, as written, without white space.
fn parameter_type(param: &SyntaxNode) -> String {
    param
        .children_with_tokens()
        .take_while(|e| e.as_node().is_none_or(|n| n.kind() != SyntaxKind::NAME))
        .filter(|e| {
            e.as_node()
                .is_none_or(|n| n.kind() != SyntaxKind::MODIFIER_LIST)
        })
        .map(|e| e.to_string())
        .collect::<String>()
        .split_whitespace()
        .collect()
}

/// Whether a record's constructor is its canonical one: compact, or taking
/// its components' names and types in order.
fn is_canonical(ctor: &SyntaxNode, record: &SyntaxNode) -> bool {
    if !ctor.children().any(|c| c.kind() == SyntaxKind::PARAM_LIST) {
        return true;
    }
    let own = parameters(ctor);
    let components = parameters(record);
    own.len() == components.len()
        && own
            .iter()
            .zip(&components)
            .all(|(p, c)| name_text(p) == name_text(c) && parameter_type(p) == parameter_type(c))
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

    /// Resolves the declaring class `TypeId` for a type declaration or
    /// anonymous / enum-constant body.
    fn resolve_owner(&mut self, owner: &SyntaxNode) -> Option<TypeId<'db>> {
        let db = self.cx.db();
        if matches!(owner.kind(), SyntaxKind::NEW_EXPR | SyntaxKind::ENUM_CONSTANT) {
            let at = anonymous_class_position(owner)?;
            let anons = self
                .anonymous
                .get_or_insert_with(|| anonymous_classes(self.cx));
            return anons.iter().find(|a| a.at == at).map(|a| a.class);
        }
        // A named type declared inside an anonymous class or enum constant body
        // belongs to that enclosing anonymous class in HIR, not to the file's
        // top-level item tree.
        let mut nested_names: Vec<SmolStr> = Vec::new();
        let mut cursor = Some(owner.clone());
        while let Some(node) = cursor {
            match node.kind() {
                SyntaxKind::NEW_EXPR | SyntaxKind::ENUM_CONSTANT => {
                    let at = anonymous_class_position(&node)?;
                    let anons = self
                        .anonymous
                        .get_or_insert_with(|| anonymous_classes(self.cx));
                    let mut tid = anons.iter().find(|a| a.at == at)?.class;
                    for name in nested_names.into_iter().rev() {
                        tid = vlie_hir::local_or_anon_member_type(db, tid, name.as_str())?;
                    }
                    return Some(tid);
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
        let self_ref = qualified_class_ref(owner)?;
        let resolved_tid =
            vlie_resolve::resolve_type_ref_to_id(db, &self.cx.import_map(), &self_ref)?;
        // Anchor to this file so `item.members` aligns with `decl_name_ranges`
        // even when multi-release projects declare the same FQN in two files.
        Some(TypeId::new(
            db,
            vlie_salsa::DeclOrigin::Source(self.cx.file().file_id(db)),
            resolved_tid.fqn(db),
        ))
    }

    /// Resolves `method`'s declaring class and member index within that class,
    /// for named types (including those nested in anonymous or enum-constant
    /// bodies) and anonymous / enum-constant bodies themselves.
    fn method_owner_and_index(&mut self, method: &SyntaxNode) -> Option<(TypeId<'db>, u32)> {
        let db = self.cx.db();
        let body = method.parent()?;
        let owner = body.parent()?;
        let tid = self.resolve_owner(&owner)?;
        if vlie_hir::is_local_or_anonymous(db, tid) {
            let methods: Vec<(u32, vlie_def::FunctionItem)> =
                vlie_hir::local_or_anon_methods(db, tid)?
                    .into_iter()
                    .filter(|(_, f)| !f.modifiers.contains(vlie_def::Modifiers::SYNTHETIC))
                    .collect();
            let declared: Vec<SyntaxNode> = body
                .children()
                .filter(|c| c.kind() == SyntaxKind::METHOD_DECL)
                .collect();
            if declared.len() != methods.len() {
                return None;
            }
            let pos = declared.iter().position(|m| m == method)?;
            return Some((tid, methods[pos].0));
        }
        let range = name_range(method)?;
        let item = class_item_of(self.cx, tid)?;
        let names = vlie_hir::decl_name_ranges(db, self.cx.file());
        let index = item.members.iter().position(|m| {
            matches!(m, vlie_def::MemberItem::Method(f)
                if names.get(f.ast_id.0 as usize) == Some(&range))
        })?;
        Some((tid, index as u32))
    }

    /// Whether `method` overrides a method of a supertype (JLS 8.4.8.1): it is
    /// neither static nor private, and the shared override resolution
    /// (`vlie_infer::overridden_methods`, comparing erased parameter types as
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
        if vlie_def::resolve_type_id_in_view(db, self.cx.view(), "java.lang", "Object").is_none() {
            return true;
        }
        let Some((tid, index)) = self.method_owner_and_index(method) else {
            return true;
        };
        let file_id = self.cx.file().file_id(db);
        let overridden = self.overrides_cache.entry(tid).or_insert_with(|| {
            vlie_infer::overridden_methods(db, file_id, tid)
                .map(|map| map.into_iter().map(|(k, v)| (k, !v.is_empty())).collect())
        });
        overridden
            .as_ref()
            .and_then(|map| map.get(&index).copied())
            .unwrap_or(true)
    }

    /// Reads a comment, a `/** */` one or a run of `///` lines, once, or
    /// `None` for one read before or one that doesn't parse.
    fn comment(&mut self, attached: &AttachedComment) -> Option<DocComment> {
        let token = attached.first_token();
        if self.read.contains(token) {
            return None;
        }
        self.read.push(token.clone());
        attached.parse()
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
            SyntaxKind::CLASS_DECL
            | SyntaxKind::INTERFACE_DECL
            | SyntaxKind::ENUM_DECL
            | SyntaxKind::RECORD_DECL
            | SyntaxKind::ANNOTATION_DECL => self.type_declaration(decl, attached),
            SyntaxKind::METHOD_DECL | SyntaxKind::CONSTRUCTOR_DECL => {
                self.executable(decl, attached);
            }
            SyntaxKind::FIELD_DECL => {
                // A record's fields are its components' or static, and javac
                // reads neither.
                if enclosing_type(decl).is_some_and(|t| t.kind() == SyntaxKind::RECORD_DECL) {
                    return;
                }
                let names: Vec<TextRange> = decl
                    .children()
                    .filter(|c| c.kind() == SyntaxKind::DECLARATOR)
                    .filter_map(|d| name_range(&d))
                    .collect();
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
                if let Some(comment) = self.comment(&attached) {
                    self.main_description(&comment, attached.first_token());
                }
            }
        }
    }

    fn type_declaration(&mut self, decl: &SyntaxNode, attached: Option<AttachedComment>) {
        // A compact source file's implicit class has no keyword, and javac
        // asks no documentation of it.
        let Some(at) = type_keyword(decl) else {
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
                let Some(comment) = self.comment(&attached) else {
                    return;
                };
                if !self.main_description(&comment, attached.first_token()) {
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
                let Some(comment) = self.comment(&attached) else {
                    return;
                };
                if !self.main_description(&comment, attached.first_token()) {
                    return;
                }
                let canonical = decl.kind() == SyntaxKind::CONSTRUCTOR_DECL
                    && enclosing_type(decl).is_some_and(|t| {
                        t.kind() == SyntaxKind::RECORD_DECL && is_canonical(decl, &t)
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
        let tags = comment.doc_tags();
        for (type_parameter, name) in expected {
            let documented = tags.iter().any(|(tag, _)| {
                matches!(tag, DocTag::Param { type_parameter: t, name: n } if *t == type_parameter && *n == name)
            });
            if !documented {
                let shown = if type_parameter {
                    SmolStr::new(format!("<{name}>"))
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
