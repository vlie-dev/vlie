// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Lexical scope and name resolution for Java annotation element values.

use smol_str::SmolStr;
use vlie_declaration_types::MemberDeclKind;
use vlie_item_tree::{MemberItem, Modifiers, Name, TypeRef};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{TypeId, WellKnownType};
use vlie_syntax_kind::SyntaxKind;
use vlie_type_model::{Nullability, Type, TypeKind};

use vlie_analysis_semantic_context::semantic::SemanticContext;
use vlie_analysis_semantic_context::semantic::common::{
    declared_class, java_declared_or_anonymous_class, resolve_class_including_local,
};
use vlie_analysis_symbols::annotation_syntax::{element_values, nameref_ident};

use super::ValueKind;
use super::literals::{primitive_kind, value_names};

/// A field a name in an element value denotes: its declared value category,
/// whether it is a constant variable, whether it is an enum constant of the
/// type it is found in, and whether it is static.
pub(super) struct FieldFacts<'db> {
    pub(super) kind: ValueKind,
    pub(super) ty: Option<Type<'db>>,
    pub(super) constant: bool,
    pub(super) enum_constant: bool,
    pub(super) is_static: bool,
}

/// What a field `owner` declares at `member_index` holds, when the member is
/// a field or an enum constant.
pub(super) fn field_facts<'db>(
    cx: &SemanticContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> Option<FieldFacts<'db>> {
    let db = cx.db();
    let (enum_constant, is_static) = if let Some(members) =
        vlie_hir_queries::local_or_anon_members(db, owner)
    {
        match members.get(member_index as usize)? {
            MemberItem::Field(field) => (false, field.modifiers.contains(Modifiers::STATIC)),
            MemberItem::EnumConstant(_) => (true, true),
            _ => return None,
        }
    } else {
        let decl = cx.type_decl(owner);
        let member = decl.member(db, member_index)?;
        match member.kind {
            MemberDeclKind::Field { .. } => (
                false,
                member.modifiers.contains(Modifiers::STATIC) || decl.kind(db).is_interface_like(),
            ),
            MemberDeclKind::EnumConstant => (true, true),
            _ => return None,
        }
    };
    let receiver = Type::new(
        db,
        TypeKind::Applied {
            base: owner,
            args: Box::new([]),
            outer: None,
        },
        Nullability::Unknown,
    );
    let ty = vlie_inference_bodies::member_field_type(
        db,
        &cx.import_map(),
        receiver,
        owner,
        member_index,
    );
    let kind = ty.map_or(ValueKind::Other, |ty| ValueKind::of_type(db, ty));
    let from = cx.file().file_id(db);
    let constant = !enum_constant
        && vlie_name_resolution::constant::field_constant(db, from, owner, member_index).is_some();
    Some(FieldFacts {
        kind,
        ty,
        constant,
        enum_constant,
        is_static,
    })
}

/// What a name in an element value denotes.
pub(super) enum Lookup<'db> {
    /// The scope resolves the whole name to this.
    Found(vlie_name_resolution::ResolvedName<'db>),
    /// No variable or type in scope has the name's first segment, which
    /// javac reports as `cant.resolve` with `kindname.variable`.
    NoFirst { at: rowan::TextRange, name: SmolStr },
    /// The name's qualifier is a type that has no member named like its last
    /// segment.
    NoMember {
        at: rowan::TextRange,
        dot: rowan::TextSize,
        name: SmolStr,
        owner: TypeId<'db>,
    },
    /// A name of three or more segments that no prefix of resolves, whose
    /// qualifier's qualifier names a package no type of has been read, which
    /// javac reports as `doesnt.exist`.
    NoPackage {
        at: rowan::TextRange,
        dot: rowan::TextSize,
        package: SmolStr,
    },
    /// The same name where the package exists and has no type named like
    /// the qualifier's last segment, which javac reports as
    /// `cant.resolve.location` with `kindname.class`.
    NoType {
        at: rowan::TextRange,
        dot: rowan::TextSize,
        name: SmolStr,
    },
}

/// How a parameter visible to an annotation value gets its value category.
#[derive(Copy, Clone)]
pub(super) enum ParamValueKind<'db> {
    /// Declared with an explicit non-`var` type.
    Declared(ValueKind),
    /// Declared with `var` or an omitted lambda parameter type, resolved via
    /// body inference in the HIR tier.
    Inferred(
        vlie_hir_queries::FunctionLoc<'db>,
        vlie_hir_queries::BindingId<'db>,
    ),
}

/// One lexical step around an annotation, ordered innermost first up to any
/// enclosing lowered statement scope.
enum ScopeStep<'db> {
    /// An enclosing class, anonymous class, or enum constant body.
    Class(TypeId<'db>),
    /// Parameters of an enclosing callable header or expression-bodied lambda.
    Parameters(rustc_hash::FxHashMap<SmolStr, ParamValueKind<'db>>),
}

/// What a simple name matches inside [`ValueScope::steps`].
enum StepLookup<'db> {
    Parameter(ParamValueKind<'db>),
    Variable(vlie_name_resolution::ResolvedName<'db>),
}

/// A callable header's parameters have explicit declared types. Use the
/// declaration's scope for a named type and retain array/varargs shape
/// from the item-tree parameter.
fn parameter_kind(cx: &SemanticContext<'_>, method: &SyntaxNode, type_ref: &TypeRef) -> ValueKind {
    match type_ref.unannotated() {
        TypeRef::Primitive(p) => primitive_kind(*p),
        TypeRef::Named { .. } => match resolve_class_including_local(cx, method, type_ref) {
            Some(tid) if tid.is(cx.db(), WellKnownType::JavaLangString) => ValueKind::Str,
            Some(_) => ValueKind::Reference,
            None => ValueKind::Other,
        },
        TypeRef::Array { .. } => ValueKind::Reference,
        _ => ValueKind::Other,
    }
}

/// The scope an annotation's element values resolve their names in, as
/// javac's `Annotate` attributes them (JLS 6.3, 9.7.1): an annotation on a
/// class in the scope around the class, one on a member in its class's
/// scope, with a method's parameters visible to the annotations on the
/// method and its parameters. Names resolve through the one class-scope
/// resolver (`vlie_name_resolution::resolve_name_in_class`): the enclosing classes'
/// members, own and inherited, then the imports, single-type and static
/// ones first, the package and `java.lang`.
pub(super) struct ValueScope<'a, 'db> {
    cx: &'a SemanticContext<'db>,
    /// The annotation, which type names in its values resolve at.
    pub(super) annotation: SyntaxNode,
    /// Lexical classes and parameter frames from the annotation outward up to
    /// [`Self::body`] (or the compilation unit root when outside a block).
    steps: Vec<ScopeStep<'db>>,
    /// Whether the annotation sits in a body, where its names resolve
    /// through the body's own scopes, its locals included.
    in_body: bool,
    /// For an annotation in a body, the body and the scope of the statement
    /// the annotation modifies, as javac's `Attr` attributes a local
    /// variable's or a local class's annotations in the environment of the
    /// statement. `None` in a body when no statement of a body maps the
    /// annotation, so no name is read.
    pub(super) body: Option<vlie_analysis_semantic_context::semantic::StatementScope<'db>>,
    /// Whether an enclosing class couldn't be resolved, so a member it
    /// declares could be missed and no name is read.
    incomplete: bool,
}

fn find_lambda_param_binding<'db>(
    cx: &SemanticContext<'db>,
    param: &SyntaxNode,
    name_node: &SyntaxNode,
) -> Option<(
    vlie_hir_queries::FunctionLoc<'db>,
    vlie_hir_queries::BindingId<'db>,
)> {
    let db = cx.db();
    cx.functions()
        .into_iter()
        .chain(vlie_hir_queries::file_field_initializers(db, cx.file()))
        .find_map(|func| {
            let body = vlie_hir_queries::function_body(db, func);
            let base = vlie_hir_queries::body_base_offset(db, func);
            let pat = body
                .source_map
                .pat_for_node(param, base)
                .or_else(|| body.source_map.pat_for_node(name_node, base))?;
            match body.body.pats[pat] {
                vlie_hir_queries::Pat::Bind { binding, .. } => Some((func, binding)),
                _ => None,
            }
        })
}

impl<'a, 'db> ValueScope<'a, 'db> {
    pub(super) fn of(cx: &'a SemanticContext<'db>, annotation: &SyntaxNode) -> Self {
        let in_body = annotation
            .ancestors()
            .any(|a| matches!(a.kind(), SyntaxKind::BLOCK | SyntaxKind::SWITCH_CASE));
        let statement = in_body.then(|| statement_scope(cx, annotation)).flatten();
        let mut steps = Vec::new();
        let mut incomplete = false;
        let file = cx.file().file_id(cx.db());
        let mut enclosing_open = true;
        let mut part: Option<SyntaxNode> = None;
        for ancestor in annotation.ancestors() {
            let prev = part.replace(ancestor.clone());
            let in_callable_header = prev
                .as_ref()
                .is_some_and(|child| child.kind() != SyntaxKind::BLOCK);
            match ancestor.kind() {
                SyntaxKind::METHOD_DECL | SyntaxKind::CONSTRUCTOR_DECL
                    if enclosing_open && in_callable_header =>
                {
                    if let Some((range, _)) = statement
                        && !range.contains_range(ancestor.text_range())
                    {
                        enclosing_open = false;
                        continue;
                    }
                    let params = if ancestor.kind() == SyntaxKind::CONSTRUCTOR_DECL {
                        vlie_item_tree::java_constructor_item_from_node(file, &ancestor)
                            .map(|item| item.params)
                    } else {
                        vlie_item_tree::method_item_from_node(
                            file,
                            &ancestor,
                            vlie_core::Language::Java,
                        )
                        .map(|item| item.params)
                    };
                    let mut frame = rustc_hash::FxHashMap::default();
                    for param in params.into_iter().flatten() {
                        frame
                            .entry(SmolStr::new(param.name.as_str()))
                            .or_insert_with(|| {
                                ParamValueKind::Declared(parameter_kind(
                                    cx,
                                    &ancestor,
                                    &param.type_ref,
                                ))
                            });
                    }
                    if !frame.is_empty() {
                        steps.push(ScopeStep::Parameters(frame));
                    }
                }
                SyntaxKind::LAMBDA_EXPR if enclosing_open && in_callable_header => {
                    if let Some((range, _)) = statement
                        && !range.contains_range(ancestor.text_range())
                    {
                        enclosing_open = false;
                        continue;
                    }
                    let release =
                        vlie_salsa::resolve_target_versions(cx.db(), cx.file().file_id(cx.db()))
                            .java;
                    let mut frame = rustc_hash::FxHashMap::default();
                    for param in lambda_param_nodes(&ancestor) {
                        let Some(name_node) =
                            param.children().find(|c| c.kind() == SyntaxKind::NAME)
                        else {
                            continue;
                        };
                        let Some(name) = ident_token(&name_node).map(|t| SmolStr::new(t.text()))
                        else {
                            continue;
                        };
                        let explicit_ty = param.children().find(|c| {
                            matches!(
                                c.kind(),
                                SyntaxKind::PRIMITIVE_TYPE
                                    | SyntaxKind::CLASS_TYPE
                                    | SyntaxKind::ARRAY_TYPE
                                    | SyntaxKind::VAR_TYPE
                            )
                        });
                        let declared = explicit_ty.as_ref().map(|ty| {
                            let tr = vlie_item_tree::java_type_ref(ty);
                            let tr = vlie_item_tree::java_variable_arity(&tr, &param).unwrap_or(tr);
                            vlie_item_tree::java_trailing_dimensions(tr, &param)
                        });
                        let kind = match declared {
                            Some(ref tr)
                                if !(release.restricts_type_name("var") && tr.is_var()) =>
                            {
                                ParamValueKind::Declared(parameter_kind(cx, &ancestor, tr))
                            }
                            _ => find_lambda_param_binding(cx, &param, &name_node).map_or(
                                ParamValueKind::Declared(ValueKind::Other),
                                |(func, binding)| ParamValueKind::Inferred(func, binding),
                            ),
                        };
                        frame.entry(name).or_insert(kind);
                    }
                    if !frame.is_empty() {
                        steps.push(ScopeStep::Parameters(frame));
                    }
                }
                kind if enclosing_open && crate::deprecation::is_type_declaration(kind) => {
                    if prev.as_ref().is_some_and(|child| {
                        vlie_analysis_symbols::scope_helpers::written_in_header(
                            &ancestor, child, annotation,
                        )
                    }) {
                        continue;
                    }
                    if let Some((range, _)) = statement
                        && !range.contains_range(ancestor.text_range())
                    {
                        enclosing_open = false;
                        continue;
                    }
                    match declared_class(cx, &ancestor) {
                        Some(tid) => steps.push(ScopeStep::Class(tid)),
                        None => incomplete = true,
                    }
                }
                SyntaxKind::NEW_EXPR | SyntaxKind::ENUM_CONSTANT
                    if enclosing_open
                        && prev
                            .as_ref()
                            .is_some_and(|child| child.kind() == SyntaxKind::CLASS_BODY) =>
                {
                    if let Some((range, _)) = statement
                        && !range.contains_range(ancestor.text_range())
                    {
                        enclosing_open = false;
                        continue;
                    }
                    match java_declared_or_anonymous_class(cx, &ancestor) {
                        Some(tid) => steps.push(ScopeStep::Class(tid)),
                        None => incomplete = true,
                    }
                }
                _ => {}
            }
        }
        ValueScope {
            cx,
            annotation: annotation.clone(),
            steps,
            in_body,
            body: statement.map(|(_, scope)| scope),
            incomplete,
        }
    }

    /// Whether the scope can read the names of its values.
    pub(super) fn readable(&self) -> bool {
        !self.incomplete && (!self.in_body || self.body.is_some())
    }

    /// Look up `name` in the lexical frames inside [`Self::body`] (or the file
    /// scope), innermost first, so inner class fields shadow outer lambda or
    /// callable parameters while outer parameters shadow outer classes.
    fn lookup_steps(&self, name: &str) -> Option<StepLookup<'db>> {
        let db = self.cx.db();
        let file = self.cx.file().file_id(db);
        for step in &self.steps {
            match step {
                ScopeStep::Class(owner) => {
                    let members =
                        vlie_name_resolution::members_over_type_closure(db, *owner, name, file);
                    if let Some(field) = vlie_name_resolution::without_functions(db, file, members)
                        .into_iter()
                        .next()
                    {
                        return Some(StepLookup::Variable(field));
                    }
                }
                ScopeStep::Parameters(params) => {
                    if let Some(&param) = params.get(name) {
                        return Some(StepLookup::Parameter(param));
                    }
                }
            }
        }
        None
    }

    /// Header and expression-lambda parameters remain in scope unless shadowed
    /// by an inner class declaration's own or inherited member.
    pub(super) fn parameter_value(&self, value: &SyntaxNode) -> Option<ParamValueKind<'db>> {
        if !self.readable() || value.kind() != SyntaxKind::NAME_EXPR {
            return None;
        }
        let segments = name_segments(value)?;
        let [(name, _, _)] = segments.as_slice() else {
            return None;
        };
        match self.lookup_steps(name) {
            Some(StepLookup::Parameter(param)) => Some(param),
            _ => None,
        }
    }

    /// What the simple name `name` denotes as a variable past [`Self::steps`].
    fn outer_variable(&self, name: &str) -> Option<vlie_name_resolution::ResolvedName<'db>> {
        let db = self.cx.db();
        let fim = self.cx.import_map();
        match self.body {
            Some((func, scope)) => {
                let body = vlie_hir_queries::function_body(db, func);
                vlie_inference_bodies::resolve_name_in_body(
                    db,
                    &fim,
                    func,
                    &body,
                    scope,
                    name,
                    vlie_name_resolution::Namespace::Value,
                    &vlie_inference_bodies::InferredFacts,
                )
                .first()
                .cloned()
            }
            None => vlie_name_resolution::resolve_name_in_class(
                db,
                &fim,
                self.cx.file().file_id(db),
                &[],
                name,
                vlie_name_resolution::Namespace::Value,
            )
            .first()
            .cloned(),
        }
    }

    /// Whether `name` names a class a body declares, which the type resolver
    /// of declarations doesn't see.
    fn local_type(&self, name: &str) -> bool {
        let Some((func, scope)) = self.body else {
            return false;
        };
        let db = self.cx.db();
        let fim = self.cx.import_map();
        let body = vlie_hir_queries::function_body(db, func);
        vlie_inference_bodies::resolve_name_in_body(
            db,
            &fim,
            func,
            &body,
            scope,
            name,
            vlie_name_resolution::Namespace::Type,
            &vlie_inference_bodies::InferredFacts,
        )
        .iter()
        .any(|found| match found {
            vlie_name_resolution::ResolvedName::Type(tid) => matches!(
                tid.origin(db),
                vlie_salsa::DeclOrigin::Local { .. } | vlie_salsa::DeclOrigin::Anonymous { .. }
            ),
            _ => false,
        })
    }

    /// What the name `value`, a name or a qualified name, denotes, or `None`
    /// when the scope can't tell: a name in a body, a parameter, a name
    /// whose qualifier is a variable, or a longer name that may start with
    /// a package.
    pub(super) fn resolve(&self, value: &SyntaxNode) -> Option<Lookup<'db>> {
        if !self.readable() {
            return None;
        }
        let segments = name_segments(value)?;
        let (first, first_at, _) = segments.first()?;
        match self.lookup_steps(first) {
            Some(StepLookup::Parameter(_)) => return None,
            Some(StepLookup::Variable(found)) => {
                return (segments.len() == 1).then_some(Lookup::Found(found));
            }
            None => {}
        }
        let db = self.cx.db();
        let file = self.cx.file().file_id(db);
        // A variable in the enclosing body, static imports, or package scope.
        if let Some(found) = self.outer_variable(first) {
            // A qualified name whose qualifier is a variable selects from
            // the variable's type, which only inference reads.
            return (segments.len() == 1).then_some(Lookup::Found(found));
        }
        // Then the longest prefix that names a type, through the type
        // resolver every other type reference goes through.
        let (last, last_at, dot) = segments.last()?;
        for end in (1..segments.len()).rev() {
            let (qualifier, name) = segments[..end].split_at(end - 1);
            let type_ref = TypeRef::named(
                qualifier
                    .iter()
                    .map(|(s, _, _)| Name::new(s.as_str()))
                    .collect::<Vec<_>>(),
                Name::new(name[0].0.as_str()),
            );
            let Some(owner) = resolve_class_including_local(self.cx, &self.annotation, &type_ref)
            else {
                continue;
            };
            // A member of a member of the type is past what this reads.
            if end != segments.len() - 1 {
                return None;
            }
            let members = vlie_name_resolution::members_over_type_closure(db, owner, last, file);
            let members = vlie_name_resolution::without_functions(db, file, members);
            return Some(match members.first() {
                Some(found) => Lookup::Found(found.clone()),
                // A nested type of that name is a type, not a variable,
                // which javac reports otherwise.
                None if !matches!(
                    vlie_name_resolution::resolve_nested_type_in(
                        db,
                        vlie_declaration_index::ClassViewKey::of_file(db, file),
                        owner,
                        last,
                    ),
                    vlie_declaration_index::NestedLookup::Absent
                ) =>
                {
                    return None;
                }
                None => {
                    let dot = (*dot)?;
                    Lookup::NoMember {
                        at: *last_at,
                        dot,
                        name: last.clone(),
                        owner,
                    }
                }
            });
        }
        if self.local_type(first) {
            return None;
        }
        // No prefix names a variable or a type. The qualifier of a value's
        // last segment is a variable or a type, never a package, so a name
        // of one or two segments is unresolved at its first.
        if segments.len() <= 2 {
            return (segments.len() == 1
                || !vlie_declaration_index::package_exists(db, vlie_core::Language::Java, first))
            .then(|| Lookup::NoFirst {
                at: *first_at,
                name: first.clone(),
            });
        }
        // A longer one is a type of a package (JLS 6.5.5.2), the segment
        // before the last named in the package the segments before it name,
        // as javac's `Attr.visitSelect` reads the qualifier with a package
        // allowed. javac finds a package to exist once it has read a type of
        // it, and never reports one named `java` missing.
        let (type_name, type_at, type_dot) = &segments[segments.len() - 2];
        let dot = (*type_dot)?;
        let package_segments = &segments[..segments.len() - 2];
        let package = package_segments
            .iter()
            .map(|(s, _, _)| s.as_str())
            .collect::<Vec<_>>()
            .join(".");
        let exists = package_segments
            .last()
            .is_some_and(|(s, _, _)| s.as_str() == "java")
            || vlie_declaration_index::package_declares_types(db, &package);
        Some(if exists {
            Lookup::NoType {
                at: *type_at,
                dot,
                name: type_name.clone(),
            }
        } else {
            Lookup::NoPackage {
                at: package_segments
                    .iter()
                    .map(|(_, at, _)| *at)
                    .reduce(|a, b| a.cover(b))
                    .unwrap_or(*type_at),
                dot,
                package: SmolStr::new(package),
            }
        })
    }
}

fn lambda_param_nodes(lambda: &SyntaxNode) -> Vec<SyntaxNode> {
    let mut params = Vec::new();
    for child in lambda.children() {
        if child.kind() == SyntaxKind::PARAM {
            params.push(child);
        } else if child.kind() == SyntaxKind::PARAM_LIST {
            params.extend(child.children().filter(|c| c.kind() == SyntaxKind::PARAM));
        }
    }
    params
}

/// The body that holds `annotation` and the scope of the statement it
/// modifies: the innermost statement around it that a body of the file maps,
/// a local variable's declaration or a local class's.
fn statement_scope<'db>(
    cx: &SemanticContext<'db>,
    annotation: &SyntaxNode,
) -> Option<(
    rowan::TextRange,
    vlie_analysis_semantic_context::semantic::StatementScope<'db>,
)> {
    let sites = cx.body_sites();
    annotation.ancestors().find_map(|node| {
        // A local variable's declaration maps each of its declarators, which
        // its annotations stand outside of.
        let statement = if node.kind() == SyntaxKind::LOCAL_VAR_DECL {
            node.children()
                .find(|c| c.kind() == SyntaxKind::DECLARATOR)
                .unwrap_or(node)
        } else {
            node
        };
        let range = statement.text_range();
        sites
            .statements
            .get(&(range, statement.kind()))
            .map(|&scope| (range, scope))
    })
}

/// Each segment of a name or a qualified name, with the range of its
/// identifier and the `.` before it.
pub(super) fn name_segments(
    value: &SyntaxNode,
) -> Option<Vec<(SmolStr, rowan::TextRange, Option<rowan::TextSize>)>> {
    let mut segments = Vec::new();
    let mut node = value.clone();
    loop {
        match node.kind() {
            SyntaxKind::NAME_EXPR => {
                let name_ref = node.children().find(|c| c.kind() == SyntaxKind::NAME_REF)?;
                let ident = ident_token(&name_ref)?;
                segments.push((SmolStr::new(ident.text()), ident.text_range(), None));
                break;
            }
            SyntaxKind::FIELD_ACCESS_EXPR => {
                let mut children = node.children();
                let inner = children.next()?;
                let name_ref = children.find(|c| c.kind() == SyntaxKind::NAME_REF)?;
                let ident = ident_token(&name_ref)?;
                let dot = node
                    .children_with_tokens()
                    .filter_map(|e| e.into_token())
                    .find(|t| t.kind() == SyntaxKind::DOT)?
                    .text_range()
                    .start();
                segments.push((SmolStr::new(ident.text()), ident.text_range(), Some(dot)));
                node = inner;
            }
            _ => return None,
        }
    }
    segments.reverse();
    Some(segments)
}

fn ident_token(node: &SyntaxNode) -> Option<vlie_parse_queries::SyntaxToken> {
    node.children_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)
}

/// Each field or enum constant a name in `annotation`'s element values
/// denotes, with its name and where javac reports a use of it: from the `.`
/// that selects it, or the simple name. Empty where javac doesn't attribute
/// the values or the value scope can't be read whole.
pub(crate) fn value_members<'db>(
    cx: &SemanticContext<'db>,
    annotation: &SyntaxNode,
) -> Vec<(TypeId<'db>, u32, SmolStr, rowan::TextRange)> {
    if !crate::annotations::attributed_by_javac(annotation) {
        return Vec::new();
    }
    let scope = ValueScope::of(cx, annotation);
    if !scope.readable() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for pair in element_values(annotation) {
        for value in &pair.values {
            for name in value_names(value) {
                let Some(Lookup::Found(vlie_name_resolution::ResolvedName::Member {
                    owner,
                    member_index,
                })) = scope.resolve(&name)
                else {
                    continue;
                };
                let Some((last, range, dot)) = name_segments(&name).and_then(|s| s.last().cloned())
                else {
                    continue;
                };
                let at = rowan::TextRange::new(dot.unwrap_or(range.start()), range.end());
                out.push((owner, member_index, last, at));
            }
        }
    }
    out
}

/// A dotted name expression read as a type name, such as the qualifier of
/// `Q.f` or the type of `Q.class`.
pub(crate) fn qualifier_type_ref(qualifier: &SyntaxNode) -> Option<TypeRef> {
    let mut segments = Vec::new();
    let mut node = qualifier.clone();
    loop {
        match node.kind() {
            SyntaxKind::NAME_EXPR => {
                segments.push(
                    node.children()
                        .find(|c| c.kind() == SyntaxKind::NAME_REF)
                        .and_then(|n| nameref_ident(&n))?,
                );
                break;
            }
            SyntaxKind::FIELD_ACCESS_EXPR => {
                let mut children = node.children();
                let inner = children.next()?;
                segments.push(
                    children
                        .find(|c| c.kind() == SyntaxKind::NAME_REF)
                        .and_then(|n| nameref_ident(&n))?,
                );
                node = inner;
            }
            _ => return None,
        }
    }
    segments.reverse();
    let name = segments.pop()?;
    Some(TypeRef::named(
        segments
            .iter()
            .map(|s| Name::new(s.as_str()))
            .collect::<Vec<_>>(),
        Name::new(name.as_str()),
    ))
}
