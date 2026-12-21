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
use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, SyntaxKind};
use vlie_def::TypeRef;
use vlie_parser::doc_comment::{
    AttachedComment, DocComment, DocTag, attached_comment, documented_declarations,
    is_anonymous_class_body,
};
use vlie_parser::{SyntaxNode, SyntaxToken};
use vlie_salsa::TypeId;

use crate::semantic::common::{class_item_of, qualified_class_ref};
use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

/// The type a type declaration declares.
fn resolve_declared<'db>(cx: &SemanticContext<'db>, decl: &SyntaxNode) -> Option<TypeId<'db>> {
    let own = qualified_class_ref(decl)?;
    vlie_resolve::resolve_type_ref_to_id(cx.db(), &cx.import_map(), &own)
}

fn object_ref() -> TypeRef {
    TypeRef::named(
        [vlie_def::Name::new("java"), vlie_def::Name::new("lang")],
        vlie_def::Name::new("Object"),
    )
}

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

    /// The types whose methods a method of the body `body` belongs to can
    /// override, `Object` among them, or `None` when one doesn't resolve.
    fn overridable(&self, body: &SyntaxNode) -> Option<Vec<TypeId<'db>>> {
        let cx = self.cx;
        let owner = body.parent()?;
        let mut types = Vec::new();
        match owner.kind() {
            // An anonymous class overrides the type it creates.
            SyntaxKind::NEW_EXPR => {
                let created = owner
                    .children()
                    .find(|c| c.kind() == SyntaxKind::CLASS_TYPE)?;
                types.push(cx.resolve_type_ref_at(&created, &vlie_def::java_type_ref(&created))?);
            }
            // An enum constant's body overrides its enum.
            SyntaxKind::ENUM_CONSTANT => {
                let constants = owner.parent()?;
                let enum_decl = constants.parent()?;
                types.push(resolve_declared(cx, &enum_decl)?);
            }
            _ => types.extend(self.supertypes(resolve_declared(cx, &owner)?)?),
        }
        types.push(cx.resolve_type_ref_at(&owner, &object_ref())?);
        Some(types)
    }

    /// The direct supertypes of `tid`, read from the item tree for a source
    /// type and from the class file otherwise, or `None` when one of a
    /// source type's doesn't resolve.
    fn supertypes(&self, tid: TypeId<'db>) -> Option<Vec<TypeId<'db>>> {
        let db = self.cx.db();
        match class_item_of(self.cx, tid) {
            Some(item) => item
                .superclass
                .iter()
                .chain(item.interfaces.iter())
                .map(|sref| vlie_resolve::resolve_supertype_ref(db, tid, sref))
                .collect(),
            None => {
                let decl = self.cx.type_decl(tid);
                let mut types: Vec<TypeId<'db>> = decl.superclass(db).into_iter().collect();
                types.extend(decl.interfaces(db).iter().copied());
                Some(types)
            }
        }
    }

    /// Whether `tid` declares a method `name` of `arity` parameters that is
    /// neither private nor static.
    fn declares(&self, tid: TypeId<'_>, name: &str, arity: usize) -> bool {
        let db = self.cx.db();
        let overridable = |visibility: vlie_def::Visibility, modifiers: vlie_def::Modifiers| {
            visibility != vlie_def::Visibility::Private
                && !modifiers.contains(vlie_def::Modifiers::STATIC)
        };
        match class_item_of(self.cx, tid) {
            Some(item) => item.members.iter().any(|m| {
                matches!(m, vlie_def::MemberItem::Method(f)
                    if f.name.as_str() == name
                        && f.params.len() == arity
                        && overridable(f.visibility, f.modifiers))
            }),
            None => {
                let decl = self.cx.type_decl(tid);
                decl.members_by_name(db, &vlie_def::Name::new(name))
                    .iter()
                    .any(|m| {
                        matches!(&m.kind, vlie_def::MemberDeclKind::Method { params, .. }
                            if decl.member_param_count(db, m.member_index).unwrap_or(params.len()) == arity)
                            && overridable(m.visibility, m.modifiers)
                    })
            }
        }
    }

    /// Whether `method` can override a method: it is neither static nor
    /// private, and a type it can override, or a supertype of one, declares
    /// a method of its name and arity that is neither. Erring towards an
    /// override, as for an overload of a generic method, misses a warning
    /// and never adds one.
    fn overrides(&self, method: &SyntaxNode) -> bool {
        let modifiers = method
            .children()
            .find(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
            .into_iter()
            .flat_map(|m| m.children_with_tokens())
            .any(|t| matches!(t.kind(), SyntaxKind::STATIC_KW | SyntaxKind::PRIVATE_KW));
        if modifiers {
            return false;
        }
        let Some(name) = name_text(method) else {
            return true;
        };
        let arity = parameters(method).len();
        let Some(mut work) = method.parent().and_then(|body| self.overridable(&body)) else {
            return true;
        };
        let mut seen = Vec::new();
        while let Some(tid) = work.pop() {
            if seen.contains(&tid) {
                continue;
            }
            seen.push(tid);
            if self.declares(tid, name.as_str(), arity) {
                return true;
            }
            match self.supertypes(tid) {
                Some(supertypes) => work.extend(supertypes),
                None => return true,
            }
        }
        false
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
        if comment.has_main_description {
            return true;
        }
        let Some((_, first)) = comment.tags.first() else {
            return false;
        };
        if !comment.tags.iter().any(|(t, _)| *t == DocTag::Deprecated) {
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
        if comment.inherits_doc {
            return;
        }
        for (type_parameter, name) in expected {
            let documented = comment.tags.iter().any(|(tag, _)| {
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
