// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Service type resolution and provider checks in module descriptors.

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_declaration_index::{DeclaredMember, TypeDecl};
use vlie_declaration_types::{DeclKind, MemberDecl, MemberDeclKind};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_inference_bodies::SubtypeChecker;
use vlie_item_tree::{ClassItem, ClassKind, MemberItem, Modifiers, TypeRef, Visibility};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{Db, DeclOrigin, FileId, SourceFile, TypeId};
use vlie_syntax_kind::SyntaxKind;
use vlie_type_hierarchy::type_resolve::{
    resolve_classfile_type_ref, resolve_type_ref_with_type_params_for_reader,
};
use vlie_type_model::{Nullability, Type, TypeKind};

use super::syntax::directive_operand_segments;
use super::{ModuleGraph, sites, visibility};

/// The segments of a name a directive writes, each with its range.
type Segments = [(SmolStr, rowan::TextRange)];

/// Reports what is wrong with the services and implementations the `uses`
/// and `provides ... with` directives of a module `body` name (JLS 7.7.3,
/// 7.7.4).
///
/// A name that gives the module no class is that error alone: javac reads it
/// as an erroneous type, which repeats nothing and breaks no rule. Of the
/// rest, a module uses a service once (J25008), which is no enum (J25028),
/// provides it once (J25009), and names each of its implementations once
/// (J25025). Each implementation is a class of this module (J25029) that the
/// service loader can create and that gives the service
/// ([`broken_provider_rule`]).
pub(super) fn emit_service_diagnostics<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    body: &SyntaxNode,
    graph: &ModuleGraph,
    inaccessible: &visibility::ReportedVisibility<'db>,
    out: &mut Vec<Diagnostic>,
) {
    let own_file = file.file_id(db);
    let mut checker = SubtypeChecker::new(
        db,
        vlie_declaration_index::ClassViewKey::of_file(db, own_file),
    );
    let names = ServiceNames {
        db,
        file,
        graph,
        own_module: graph.owning_module_index(db, file),
        inaccessible,
    };
    let mut used = FxHashSet::default();
    let mut provided: FxHashMap<TypeId<'db>, FxHashSet<TypeId<'db>>> = FxHashMap::default();
    for directive in body
        .children()
        .filter(|c| c.kind() == SyntaxKind::MODULE_DIRECTIVE)
    {
        let (keyword, operands) = directive_operand_segments(&directive);
        let Some((service_name, implementations)) = operands.split_first() else {
            continue;
        };
        let service_text = dotted(service_name);
        match keyword.as_deref() {
            Some("uses") => {
                let Some(service) = names.service(&directive, service_name, out) else {
                    continue;
                };
                let decl = vlie_declaration_index::type_decl_from(db, own_file, service);
                if decl.kind(db) == DeclKind::Enum {
                    out.push(Diagnostic::with_args(
                        DiagnosticKind::ServiceIsEnum,
                        covering(service_name),
                        [service_text],
                    ));
                } else if !used.insert(service) {
                    out.push(Diagnostic::with_args(
                        DiagnosticKind::DuplicateUses,
                        directive.text_range(),
                        [service_text],
                    ));
                }
            }
            Some("provides") => {
                let service = names.service(&directive, service_name, out);
                let mut seen = service.and_then(|service| provided.remove(&service));
                if seen.is_some() {
                    out.push(Diagnostic::with_args(
                        DiagnosticKind::RepeatedProvidesForService,
                        directive.text_range(),
                        [service_text.clone()],
                    ));
                }
                for segments in implementations {
                    let Some((implementation, in_module)) =
                        names.implementation(&directive, segments, out)
                    else {
                        continue;
                    };
                    let name = dotted(segments);
                    let repeated = !seen.get_or_insert_default().insert(implementation);
                    if service.is_some() && !in_module && !repeated {
                        let keyword = directive
                            .children_with_tokens()
                            .filter_map(|e| e.into_token())
                            .find(|t| t.kind() == SyntaxKind::IDENT)
                            .map_or_else(|| directive.text_range(), |t| t.text_range());
                        out.push(Diagnostic::with_args(
                            DiagnosticKind::ServiceImplementationNotInModule,
                            keyword,
                            [name.clone()],
                        ));
                    }
                    let fault =
                        broken_provider_rule(db, file, &mut checker, implementation, service)
                            .or(repeated.then_some(DiagnosticKind::DuplicateServiceImplementation));
                    let Some(kind) = fault else {
                        continue;
                    };
                    let at = covering(segments);
                    out.push(match kind {
                        DiagnosticKind::InvalidServiceImplementation
                        | DiagnosticKind::ProviderMethodReturnNotService
                        | DiagnosticKind::DuplicateServiceImplementation => {
                            Diagnostic::with_args(kind, at, [name, service_text.clone()])
                        }
                        _ => Diagnostic::with_args(kind, at, [name]),
                    });
                }
                if let (Some(service), Some(seen)) = (service, seen) {
                    provided.insert(service, seen);
                }
            }
            _ => {}
        }
    }
}

/// The name `segments` write.
fn dotted(segments: &Segments) -> SmolStr {
    let names: Vec<&str> = segments.iter().map(|(name, _)| name.as_str()).collect();
    SmolStr::new(names.join("."))
}

/// The range from the first of `segments`, of which there is one, to the
/// last.
fn covering(segments: &Segments) -> rowan::TextRange {
    segments
        .iter()
        .map(|(_, range)| *range)
        .reduce(|a, b| a.cover(b))
        .unwrap_or_default()
}

/// The start of the `.` in `directive` that selects the segment at `range`,
/// where javac reports a qualified name.
fn selecting_dot(directive: &SyntaxNode, range: rowan::TextRange) -> Option<rowan::TextSize> {
    directive
        .children_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| t.kind() == SyntaxKind::DOT && t.text_range().end() <= range.start())
        .last()
        .map(|t| t.text_range().start())
}

/// Attributes the type names of one module declaration's directives.
struct ServiceNames<'a, 'db> {
    db: &'db dyn Db,
    file: SourceFile,
    graph: &'a ModuleGraph,
    own_module: Option<usize>,
    inaccessible: &'a visibility::ReportedVisibility<'db>,
}

impl<'db> ServiceNames<'_, 'db> {
    /// The service `segments` name, or `None` once its error is reported.
    fn service(
        &self,
        directive: &SyntaxNode,
        segments: &Segments,
        out: &mut Vec<Diagnostic>,
    ) -> Option<TypeId<'db>> {
        let service = self.visible(directive, segments, out)?;
        self.accessible(directive, segments, service, out)
    }

    /// The implementation `segments` name, and whether it is a class of this
    /// module, or `None` once its error is reported. javac finds a class of
    /// this module whatever its access, for [`broken_provider_rule`] to ask
    /// whether it is `public`.
    fn implementation(
        &self,
        directive: &SyntaxNode,
        segments: &Segments,
        out: &mut Vec<Diagnostic>,
    ) -> Option<(TypeId<'db>, bool)> {
        let implementation = self.visible(directive, segments, out)?;
        // A source file in no module is a layout the compilation rejects on
        // its own, so only a class file or another named module's file is no
        // part of this one.
        let in_module = match implementation.origin(self.db) {
            DeclOrigin::Source(file) => self
                .db
                .lookup_file(file)
                .and_then(|file| self.graph.owning_module_index(self.db, file))
                .is_none_or(|owner| Some(owner) == self.own_module),
            _ => false,
        };
        if !in_module {
            self.accessible(directive, segments, implementation, out)?;
        }
        Some((implementation, in_module))
    }

    /// The type `segments` name. A name of no type is reported here
    /// (J06001, J06007), and one of a package the module can't see was
    /// reported as that.
    fn visible(
        &self,
        directive: &SyntaxNode,
        segments: &Segments,
        out: &mut Vec<Diagnostic>,
    ) -> Option<TypeId<'db>> {
        let Some(named) = sites::directive_type(self.db, self.file, &dotted(segments)) else {
            out.extend(self.unresolved(directive, segments));
            return None;
        };
        (!self.inaccessible.types.contains(&named)).then_some(named)
    }

    /// `named`, unless its access or that of a class around it keeps it from
    /// the module declaration (J04006). As at an import, javac reads a
    /// top-level class it can't use as a package, and so reports the name of
    /// the class after it.
    fn accessible(
        &self,
        directive: &SyntaxNode,
        segments: &Segments,
        named: TypeId<'db>,
        out: &mut Vec<Diagnostic>,
    ) -> Option<TypeId<'db>> {
        let Some(hidden) = hidden_class(self.db, self.file.file_id(self.db), named) else {
            return Some(named);
        };
        let depth = named.fqn(self.db).class_path.len();
        let reported = hidden.depth.max(1).min(depth - 1);
        let diagnostic = Diagnostic::with_args(
            DiagnosticKind::InaccessibleType,
            covering(segments),
            [hidden.name, SmolStr::new_static(hidden.access)],
        );
        let dot = (segments.len() + reported)
            .checked_sub(depth)
            .and_then(|segment| selecting_dot(directive, segments.get(segment)?.1));
        out.push(match dot {
            Some(dot) => diagnostic.with_reported_at(dot),
            None => diagnostic,
        });
        None
    }

    /// The error of `segments`, which name no type (JLS 6.5.5): a simple
    /// name, a member type of a type that exists, and a type of a package
    /// that exists are `J06007`, at the name javac reports `cant.resolve` or
    /// `cant.resolve.location` for, and a qualifier that is neither a type
    /// nor an existing package is `J06001`, at the qualifier javac reports
    /// `doesnt.exist` for.
    fn unresolved(&self, directive: &SyntaxNode, segments: &Segments) -> Option<Diagnostic> {
        let (last, qualifier) = segments.split_last()?;
        let qualifier_is_type = (1..=qualifier.len()).any(|end| {
            sites::directive_type(self.db, self.file, &dotted(&qualifier[..end])).is_some()
        });
        let package = dotted(qualifier);
        // javac names a missing package only when no type of it has been
        // read, and never a package whose simple name is `java`
        // (`Resolve.SymbolNotFoundError.getDiagnostic`); attributing a
        // directive reads no subpackage first, so a package exists when it
        // declares a type itself.
        let package_exists = qualifier.last().is_some_and(|(simple, _)| simple == "java")
            || vlie_declaration_index::package_declares_types(self.db, &package);
        let diagnostic = if qualifier.is_empty() || qualifier_is_type || package_exists {
            Diagnostic::with_args(DiagnosticKind::UnresolvedTypeRef, last.1, [last.0.clone()])
        } else {
            Diagnostic::with_args(
                DiagnosticKind::UnresolvedQualifierSegment,
                covering(qualifier),
                [package],
            )
        };
        let dot = selecting_dot(directive, last.1).filter(|_| !qualifier.is_empty());
        Some(match dot {
            Some(dot) => diagnostic.with_reported_at(dot),
            None => diagnostic,
        })
    }
}

/// A class on the path to a type that keeps the type from a module
/// declaration.
pub(super) struct HiddenClass {
    /// How many classes the class is declared in.
    depth: usize,
    name: SmolStr,
    /// The access it has.
    access: &'static str,
}

/// The first class on the path to `named` that the module declaration in
/// `file` has no access to (JLS 6.6.1). The declaration stands in no package
/// and no class, so it reaches `public` classes alone.
pub(super) fn hidden_class<'db>(
    db: &'db dyn Db,
    file: FileId,
    named: TypeId<'db>,
) -> Option<HiddenClass> {
    let view = vlie_declaration_index::ClassViewKey::of_file(db, file);
    let path = named.fqn(db);
    let mut enclosing = None;
    for (depth, name) in path.class_path.iter().enumerate() {
        let class = match enclosing {
            _ if depth + 1 == path.class_path.len() => named,
            None => vlie_declaration_index::resolve_type_id_from(
                db,
                file,
                &path.package,
                name.as_str(),
            )?,
            Some(outer) => {
                vlie_declaration_index::declared_nested_type_id_in(db, view, outer, name.as_str())?
            }
        };
        enclosing = Some(class);
        let access = match vlie_declaration_index::type_decl_from(db, file, class).visibility(db) {
            Visibility::Public | Visibility::Internal => continue,
            Visibility::Protected => "protected",
            Visibility::PackagePrivate => "package-private",
            Visibility::Private => "private",
        };
        return Some(HiddenClass {
            depth,
            name: name.clone(),
            access,
        });
    }
    None
}

/// The first rule of a service provider that `provider` breaks as an
/// implementation of `service`, in the order javac's
/// `Modules.visitProvides` checks them, which reports one fault at a name:
/// the class is `public` (J04008); its public static `provider()`, when it
/// declares one, returns a subtype of the service (J25039) and waives the
/// rest; else it is a subtype of the service and not abstract (J25010), no
/// inner class (J25032), and has a constructor without parameters (J25030)
/// that is `public` (J25031). Every class is a subtype of a `service` that is
/// none, which was reported as that.
fn broken_provider_rule<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    checker: &mut SubtypeChecker<'db>,
    provider: TypeId<'db>,
    service: Option<TypeId<'db>>,
) -> Option<DiagnosticKind> {
    let decl = vlie_declaration_index::type_decl_from(db, file.file_id(db), provider);
    if decl.visibility(db) != Visibility::Public {
        return Some(DiagnosticKind::ServiceImplementationNotPublic);
    }
    if let Some(method) = provider_method(db, &decl) {
        let gives_service = service
            .is_none_or(|service| provides_service(db, file, checker, provider, method, service));
        return (!gives_service).then_some(DiagnosticKind::ProviderMethodReturnNotService);
    }
    let is_abstract = matches!(
        decl.kind(db),
        DeclKind::Interface | DeclKind::FunInterface | DeclKind::AnnotationDecl
    ) || decl.modifiers(db).contains(Modifiers::ABSTRACT);
    if is_abstract || service.is_some_and(|service| !is_subtype_id(db, checker, provider, service))
    {
        return Some(DiagnosticKind::InvalidServiceImplementation);
    }
    if decl.is_inner_class(db) {
        return Some(DiagnosticKind::ServiceImplementationIsInner);
    }
    let constructors: Vec<_> = decl
        .members(db)
        .iter()
        .filter(|member| matches!(member.kind, MemberDeclKind::Constructor { .. }))
        .map(|member| (takes_nothing(db, &decl, member), member.visibility))
        .collect();
    if constructors.is_empty() {
        return match source_class_item(db, provider) {
            // The constructor a class has by default is as accessible as the
            // class (JLS 8.8.9), except that an enum's is private (JLS
            // 8.9.2), and so is that of a Kotlin object.
            Some(class) => matches!(
                class.kind,
                ClassKind::Enum | ClassKind::Object | ClassKind::CompanionObject
            )
            .then_some(DiagnosticKind::ServiceImplementationConstructorNotPublic),
            // Every class file has a constructor, so one that lists none is
            // a signature file of the JDK, which leaves the private ones
            // out. With `--release` javac compiles against that file.
            None => vlie_salsa::resolve_target_versions(db, file.file_id(db))
                .java_release
                .then_some(DiagnosticKind::ServiceImplementationWithoutNoArgsConstructor),
        };
    }
    let mut callable = constructors
        .iter()
        .filter(|(takes_nothing, _)| *takes_nothing)
        .peekable();
    if callable.peek().is_none() {
        return Some(DiagnosticKind::ServiceImplementationWithoutNoArgsConstructor);
    }
    (!callable.any(|(_, visibility)| *visibility == Visibility::Public))
        .then_some(DiagnosticKind::ServiceImplementationConstructorNotPublic)
}

/// Whether the method or constructor `member` of `decl` declares no
/// parameters. In a class file the constants of an enum pass its constructor
/// their name and ordinal before what its source declares.
fn takes_nothing(db: &dyn Db, decl: &TypeDecl, member: &MemberDecl) -> bool {
    let (params, implicit) = match &member.kind {
        MemberDeclKind::Constructor { params } if decl.kind(db) == DeclKind::Enum => {
            (params, "(Ljava/lang/String;I)")
        }
        MemberDeclKind::Constructor { params } | MemberDeclKind::Method { params, .. } => {
            (params, "()")
        }
        _ => return false,
    };
    decl.jvm_member_descriptor(member.member_index)
        .map_or(params.is_empty(), |descriptor| {
            descriptor.starts_with(implicit)
        })
}

/// The public static method `provider()` without parameters that `decl`
/// declares, which the service loader calls in place of a constructor (JLS
/// 7.7.4).
fn provider_method(db: &dyn Db, decl: &TypeDecl) -> Option<u32> {
    decl.members(db)
        .iter()
        .find(|member| {
            member.name.as_str() == "provider"
                && matches!(member.kind, MemberDeclKind::Method { .. })
                && member.modifiers.contains(Modifiers::STATIC)
                && member.visibility == Visibility::Public
                && takes_nothing(db, decl, member)
        })
        .map(|member| member.member_index)
}

/// Whether the `provider()` method at `index` of `provider`, which `file`
/// reads, returns a subtype of `service`.
fn provides_service<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    checker: &mut SubtypeChecker<'db>,
    provider: TypeId<'db>,
    index: u32,
    service: TypeId<'db>,
) -> bool {
    let view = checker.view();
    // A Kotlin method may be projected as static on the service provider
    // from a companion object. Its signature is written in that companion.
    let (owner, index) = if matches!(provider.origin(db), DeclOrigin::Source(_)) {
        let DeclaredMember::Member { owner, index } =
            vlie_declaration_index::declared_member(db, view, provider, index)
        else {
            return true;
        };
        (owner, index)
    } else {
        (provider, index)
    };
    let declaration_view = match owner.origin(db) {
        DeclOrigin::Source(declaring) => {
            vlie_declaration_index::ClassViewKey::of_file(db, declaring)
        }
        _ => view,
    };
    let Some(signature) = vlie_type_relations::member_parameters::declared_signature(
        db,
        declaration_view,
        owner,
        index,
    ) else {
        return true;
    };
    let Some(returned) = signature.ret else {
        return signature.expression_body;
    };
    let class_params = vlie_hir_queries::class_type_params(db, declaration_view, owner);
    let class_names: Vec<_> = class_params
        .iter()
        .enumerate()
        .map(|(index, param)| (param.name.as_str(), index as u16))
        .collect();
    let method_names: Vec<_> = signature
        .type_params
        .iter()
        .enumerate()
        .map(|(index, (name, _))| (name.as_str(), index as u16))
        .collect();
    let Some(method_owner) = (if method_names.is_empty() {
        Some(owner)
    } else {
        vlie_hir_queries::method_type_param_owner_in_view(db, declaration_view, owner, index)
    }) else {
        return true;
    };
    let enclosing = Some((class_names.as_slice(), owner));
    let returned = match owner.origin(db) {
        DeclOrigin::Source(declaring) => {
            let Some(declaring) = db.lookup_file(declaring) else {
                return true;
            };
            let imports = vlie_name_resolution::import_map::file_import_map(db, declaring);
            let ty = resolve_type_ref_with_type_params_for_reader(
                db,
                &imports,
                &returned,
                &method_names,
                method_owner,
                enclosing,
                file.file_id(db),
            );
            if declaring.language(db).is_kotlin() {
                vlie_type_views::java_view::kotlin_type_for_java(db, ty)
            } else {
                ty
            }
        }
        _ => {
            resolve_classfile_type_ref(db, view, &returned, &method_names, method_owner, enclosing)
        }
    };
    let returned = vlie_type_views::platform_reading::canonicalize_type_in_view(db, view, returned);
    // JPMS checks a JVM class relation, independent of null annotations on
    // a source or compiled provider's result.
    let service = nominal_type(db, service).with_nullability_stripped(db);
    if matches!(returned.kind(db), TypeKind::Primitive(_) | TypeKind::Unit) {
        return false;
    }
    if checker.is_subtype(returned, service) {
        return true;
    }
    // Missing facts in a return type or one of its transitive bounds are
    // reported at the signature; don't repeat them at the provides directive.
    let mut pending = vec![returned];
    let mut seen = FxHashSet::default();
    while let Some(ty) = pending.pop() {
        if !seen.insert(ty) {
            continue;
        }
        match ty.kind(db) {
            TypeKind::Error => return true,
            TypeKind::TypeParam { owner, index } => {
                let bounds =
                    vlie_inference_bodies::type_parameter_upper_bounds(db, view, *owner, *index);
                if bounds.is_empty() {
                    let Some(object) = vlie_declaration_index::resolve_type_id_in_view(
                        db,
                        view,
                        "java.lang",
                        "Object",
                    ) else {
                        return true;
                    };
                    if checker.is_subtype(nominal_type(db, object), service) {
                        return true;
                    }
                }
                pending.extend(bounds);
            }
            TypeKind::Intersection(parts) => pending.extend(parts.iter().copied()),
            TypeKind::Array(_)
                if [
                    ("java.lang", "Object"),
                    ("java.lang", "Cloneable"),
                    ("java.io", "Serializable"),
                ]
                .iter()
                .any(|(package, name)| {
                    vlie_declaration_index::resolve_type_id_in_view(db, view, package, name)
                        .is_none()
                }) =>
            {
                return true;
            }
            _ => {}
        }
    }
    false
}

/// The item-tree class of `tid` when a source file declares it.
fn source_class_item(db: &dyn Db, tid: TypeId<'_>) -> Option<ClassItem> {
    let DeclOrigin::Source(file) = tid.origin(db) else {
        return None;
    };
    let sf = db.lookup_file(file)?;
    let tree = vlie_item_tree::queries::item_tree(db, sf);
    let loc = vlie_declaration_index::locate_class_path(tree, &tid.fqn(db).class_path)?;
    vlie_declaration_index::navigate_class_item(tree, &loc).cloned()
}

/// The type written on member `index` of `owner`, a class of a source file:
/// a field's or a property's, or what a method returns.
pub(super) fn source_member_type(db: &dyn Db, owner: TypeId<'_>, index: u32) -> Option<TypeRef> {
    let DeclOrigin::Source(file) = owner.origin(db) else {
        return None;
    };
    let tree = vlie_item_tree::queries::item_tree(db, db.lookup_file(file)?);
    let loc = vlie_declaration_index::locate_class_path(tree, &owner.fqn(db).class_path)?;
    let class = vlie_declaration_index::navigate_class_item(tree, &loc)?;
    match class.members.get(index as usize)? {
        MemberItem::Field(field) => Some(field.type_ref.clone()),
        MemberItem::Property(property) => property.type_ref.clone(),
        MemberItem::Method(method) => method.return_type.clone(),
        _ => None,
    }
}

/// Whether `sub` is a subtype of `sup`, comparing bare nominal types by id.
fn is_subtype_id<'db>(
    db: &'db dyn Db,
    checker: &mut SubtypeChecker<'db>,
    sub: TypeId<'db>,
    sup: TypeId<'db>,
) -> bool {
    sub == sup || checker.is_subtype(nominal_type(db, sub), nominal_type(db, sup))
}

fn nominal_type<'db>(db: &'db dyn Db, base: TypeId<'db>) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    )
}
