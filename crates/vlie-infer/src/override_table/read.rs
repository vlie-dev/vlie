// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Reads the members one supertype declares into table entries.

use super::*;

/// How the signatures of one declaring type resolve.
pub(super) struct Reader<'db> {
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
    imports: Option<Arc<vlie_resolve::FileImportMap<'db>>>,
    class_names: Vec<(String, u16)>,
    arguments: Vec<Type<'db>>,
    java: bool,
    mapped: bool,
}

impl<'db> Reader<'db> {
    fn read(
        &self,
        reference: &TypeRef,
        method_names: &[(&str, u16)],
        method_owner: TypeId<'db>,
    ) -> Option<Type<'db>> {
        let ty = self.declared(reference, method_names, method_owner);
        self.seen_from_kotlin(ty)
    }

    /// The parameter `written`, its erasure taken before Kotlin reads it.
    fn parameter(
        &self,
        written: &TypeRef,
        method_names: &[(&str, u16)],
        method_owner: TypeId<'db>,
        vararg: bool,
        default: bool,
    ) -> TableParameter<'db> {
        let declared = self.declared(written, method_names, method_owner);
        TableParameter {
            erasure: parameter_erasure_name(self.db, self.view, declared),
            ty: self.seen_from_kotlin(declared),
            vararg,
            default,
        }
    }

    /// `reference` with the supertype's arguments.
    fn declared(
        &self,
        reference: &TypeRef,
        method_names: &[(&str, u16)],
        method_owner: TypeId<'db>,
    ) -> Type<'db> {
        let db = self.db;
        let class_names: Vec<(&str, u16)> = self
            .class_names
            .iter()
            .map(|(name, i)| (name.as_str(), *i))
            .collect();
        let enclosing = Some((class_names.as_slice(), self.owner));
        let ty = match self.imports.as_deref() {
            Some(imports) => resolve_type_ref_with_type_params(
                db,
                imports,
                reference,
                method_names,
                method_owner,
                enclosing,
            ),
            None => resolve_classfile_type_ref(
                db,
                self.view,
                reference,
                method_names,
                method_owner,
                enclosing,
            ),
        };
        substitute_owner_type_params(db, self.owner, ty, &self.arguments, None)
    }

    fn seen_from_kotlin(&self, ty: Type<'db>) -> Option<Type<'db>> {
        let db = self.db;
        let ty = crate::platform_reading::canonicalize_type_in_view(db, self.view, ty);
        let ty = if self.java {
            ty.with_nullability_stripped(db)
        } else {
            ty
        };
        (!ty.has_infer_var(db) && signature_type_is_known(db, ty)).then_some(ty)
    }
}

/// A modeled Kotlin builtin supplies its classifier, variance and hierarchy
/// even when no standard library supplies its members. Such a type can take
/// part in a signature comparison; only genuinely unresolved types cannot.
fn signature_type_is_known<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
    if !ty.has_error(db) {
        return true;
    }
    let mut pending = vec![ty];
    let mut visited = FxHashSet::default();
    while let Some(ty) = pending.pop() {
        if !ty.has_error(db) || !visited.insert(ty) {
            continue;
        }
        if let Some(enhancement) = ty.warning_enhancement(db) {
            pending.push(enhancement.ty);
        }
        match ty.kind(db) {
            TypeKind::Error => return false,
            TypeKind::Applied { base, args, outer } => {
                if matches!(base.origin_ref(db), DeclOrigin::Error)
                    && !vlie_def::is_kotlin_builtin(base.fqn_ref(db))
                {
                    return false;
                }
                pending.extend(args.iter().filter_map(TypeArg::inner));
                pending.extend(outer.iter().copied());
            }
            TypeKind::Array(element) | TypeKind::Alias { expansion: element, .. } => {
                pending.push(*element);
            }
            TypeKind::Function { receiver, params, ret, .. } => {
                pending.extend(receiver.iter().copied());
                pending.extend(params.iter().copied());
                pending.push(*ret);
            }
            TypeKind::Intersection(parts) => pending.extend(parts.iter().copied()),
            TypeKind::Flexible { lower, upper } => pending.extend([*lower, *upper]),
            TypeKind::Captured { upper, lower, .. } => {
                pending.push(*upper);
                pending.extend(lower.iter().copied());
            }
            TypeKind::Never | TypeKind::Unit | TypeKind::Primitive(_)
            | TypeKind::IntegerLiteral(_) | TypeKind::TypeParam { .. }
            | TypeKind::InferVar { .. } => {}
        }
    }
    true
}

/// The functions and properties of `owner` a subclass can see, `owner`'s
/// type variables taking `arguments`.
pub(super) fn read_members<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
    arguments: &[Type<'db>],
) -> SupertypeMembers<'db> {
    let decl = vlie_def::type_decl_in(db, view, owner);
    let interface = matches!(
        decl.kind(db),
        DeclKind::Interface | DeclKind::FunInterface | DeclKind::AnnotationDecl
    );
    let java = vlie_def::declaring_language(db, view, owner) == Some(Language::Java);
    let mut result = SupertypeMembers {
        members: Vec::new(),
        complete: decl.kind(db) != DeclKind::Error,
        java,
        interface,
    };
    let imports = match owner.origin(db) {
        DeclOrigin::Source(file) => db
            .lookup_file(file)
            .map(|file| vlie_resolve::file_import_map(db, file)),
        _ => None,
    };
    let reader = Reader {
        db,
        view,
        owner,
        imports,
        class_names: decl
            .type_params(db)
            .iter()
            .enumerate()
            .map(|(i, p)| (p.name.to_string(), i as u16))
            .collect(),
        arguments: arguments.to_vec(),
        java,
        mapped: java && is_mapped(db, owner),
    };
    match owner.origin(db) {
        DeclOrigin::Source(_) => {
            let Some(item) = crate::abstract_members::source_class(db, view, owner) else {
                result.complete = false;
                return result;
            };
            for (index, member) in item.members.iter().enumerate() {
                let index = index as u32;
                match member {
                    vlie_def::MemberItem::Method(f) => {
                        if f.visibility == Visibility::Private
                            || f.modifiers.contains(Modifiers::STATIC)
                        {
                            continue;
                        }
                        result
                            .members
                            .push(source_function(&reader, index, f, interface));
                    }
                    vlie_def::MemberItem::Property(p) => {
                        if p.visibility == Visibility::Private {
                            continue;
                        }
                        result
                            .members
                            .push(source_property(&reader, index, p, interface));
                    }
                    _ => {}
                }
            }
        }
        DeclOrigin::Bytecode => {
            result.complete &= decl.companion_fact(db) != CompanionFact::Unknown;
            read_class_file(&reader, &decl, interface, &mut result.members);
        }
        // A builtin no library declares has a model without members, and a
        // local or anonymous class is no supertype a Kotlin class can name
        // from outside its body.
        _ => result.complete = false,
    }
    result
}

fn source_function<'db>(
    reader: &Reader<'db>,
    index: u32,
    f: &vlie_def::FunctionItem,
    interface: bool,
) -> TableMember<'db> {
    let db = reader.db;
    let method_owner = vlie_def::method_type_param_owner_in_view(
        db,
        reader.view,
        reader.owner,
        index,
        f.name.as_str(),
    );
    let method_names: Vec<(&str, u16)> = f
        .type_params
        .iter()
        .enumerate()
        .map(|(i, p)| (p.name.as_str(), i as u16))
        .collect();
    let read = |r: &TypeRef| reader.read(r, &method_names, method_owner);
    let receivers = f
        .receiver_type
        .iter()
        .chain(f.context_params.iter().map(|p| &p.type_ref))
        .map(read)
        .collect();
    let parameters = f
        .params
        .iter()
        .map(|p| {
            let vararg = p.modifiers.contains(Modifiers::VARARG);
            // Java writes the array, Kotlin the element.
            let written = match p.type_ref.unannotated() {
                TypeRef::Array { element, .. } if reader.java && vararg => element,
                _ => &p.type_ref,
            };
            reader.parameter(
                written,
                &method_names,
                method_owner,
                vararg,
                p.has_default(),
            )
        })
        .collect();
    let ty = match &f.return_type {
        Some(written) => read(written),
        None if f.has_expression_body => None,
        None => Some(crate::kotlin_view::unit_type(db, reader.view)),
    };
    let modifiers = f.modifiers;
    let is_abstract = modifiers.contains(Modifiers::ABSTRACT)
        || interface && !f.has_body && !modifiers.contains(Modifiers::DEFAULT);
    TableMember {
        owner: reader.owner,
        index,
        name: f.name.clone(),
        property: false,
        is_var: false,
        suspend: modifiers.contains(Modifiers::SUSPEND),
        is_override: modifiers.contains(Modifiers::OVERRIDE),
        is_final: source_final(modifiers, interface || reader.java),
        is_abstract,
        is_java: reader.java,
        in_interface: interface,
        mapped: reader.mapped,
        from_any: false,
        inaccessible: false,
        package_private: f.visibility == Visibility::PackagePrivate,
        receivers,
        extension: f.receiver_type.is_some(),
        parameters,
        ty,
        method_owner,
        type_parameters: f.type_params.len() as u16,
    }
}

/// Whether a source member with `modifiers` can't be overridden. A Kotlin
/// class's member is final unless it opens itself; an interface's or a Java
/// class's only when it says so.
fn source_final(modifiers: Modifiers, open_by_default: bool) -> bool {
    modifiers.contains(Modifiers::FINAL)
        || !open_by_default
            && !(modifiers.contains(Modifiers::OPEN)
                || modifiers.contains(Modifiers::ABSTRACT)
                || modifiers.contains(Modifiers::OVERRIDE))
}

fn source_property<'db>(
    reader: &Reader<'db>,
    index: u32,
    p: &vlie_def::PropertyItem,
    interface: bool,
) -> TableMember<'db> {
    let db = reader.db;
    let method_owner = vlie_def::method_type_param_owner_in_view(
        db,
        reader.view,
        reader.owner,
        index,
        p.name.as_str(),
    );
    let names: Vec<(&str, u16)> = p
        .type_params
        .iter()
        .enumerate()
        .map(|(i, p)| (p.name.as_str(), i as u16))
        .collect();
    let read = |r: &TypeRef| reader.read(r, &names, method_owner);
    let modifiers = p.modifiers;
    TableMember {
        owner: reader.owner,
        index,
        name: p.name.clone(),
        property: true,
        is_var: p.is_var,
        suspend: false,
        is_override: modifiers.contains(Modifiers::OVERRIDE),
        is_final: source_final(modifiers, interface),
        is_abstract: modifiers.contains(Modifiers::ABSTRACT)
            || interface && !p.has_getter && !p.has_delegate,
        is_java: false,
        in_interface: interface,
        mapped: false,
        from_any: false,
        inaccessible: false,
        package_private: p.visibility == Visibility::PackagePrivate,
        receivers: p
            .receiver_type
            .iter()
            .chain(p.context_params.iter().map(|p| &p.type_ref))
            .map(read)
            .collect(),
        extension: p.receiver_type.is_some(),
        parameters: Box::default(),
        ty: p.type_ref.as_ref().and_then(read),
        method_owner,
        type_parameters: p.type_params.len() as u16,
    }
}

fn read_class_file<'db>(
    reader: &Reader<'db>,
    decl: &vlie_def::TypeDecl,
    interface: bool,
    out: &mut Vec<TableMember<'db>>,
) {
    let db = reader.db;
    for member in decl.members(db).iter() {
        let property = match member.kind {
            MemberDeclKind::Method { .. } => false,
            MemberDeclKind::Property { .. } => true,
            _ => continue,
        };
        if member.visibility == Visibility::Private
            || member.modifiers.contains(Modifiers::STATIC)
            || member.modifiers.contains(Modifiers::SYNTHETIC)
        {
            continue;
        }
        let index = member.member_index;
        let (name, modality) = match decl.kotlin_declaration(index) {
            Some(KotlinMemberDeclaration::Declared(d)) => {
                (d.name, Some((d.is_final, d.is_abstract)))
            }
            Some(KotlinMemberDeclaration::Generated) => continue,
            None => (member.name.clone(), None),
        };
        let method_owner = vlie_def::method_type_param_owner_in_view(
            db,
            reader.view,
            reader.owner,
            index,
            member.name.as_str(),
        );
        let signature = (!property)
            .then(|| declared_signature(db, reader.view, reader.owner, index))
            .flatten();
        let type_params = signature
            .as_ref()
            .map(|s| s.type_params.as_slice())
            .unwrap_or_default();
        let names: Vec<(&str, u16)> = type_params
            .iter()
            .enumerate()
            .map(|(i, (name, _))| (name.as_str(), i as u16))
            .collect();
        let read = |r: &TypeRef| reader.read(r, &names, method_owner);
        let receiver = decl.kotlin_receiver_type(index);
        let extension = receiver.is_some();
        let receivers = receiver
            .into_iter()
            .chain(decl.kotlin_context_parameter_types(index))
            .map(|r| read(&r))
            .collect();
        let parameters = match (&signature, &member.kind) {
            (Some(signature), MemberDeclKind::Method { params, .. }) => signature
                .params
                .iter()
                .enumerate()
                .map(|(i, written)| {
                    let vararg = match params.get(i) {
                        Some(p) if p.is_vararg => true,
                        _ => signature.varargs && i + 1 == signature.params.len(),
                    };
                    let element = match written.unannotated() {
                        TypeRef::Array { element, .. } if vararg => Some(element),
                        _ => None,
                    };
                    let default = params.get(i).is_some_and(|p| p.has_default);
                    let mut parameter = reader.parameter(
                        element.map_or(written, |e| e),
                        &names,
                        method_owner,
                        vararg,
                        default,
                    );
                    // Metadata can write a `vararg` parameter as its array.
                    if vararg
                        && element.is_none()
                        && let Some(ty) = parameter.ty
                        && let TypeKind::Applied { args, .. } = ty.kind(db)
                        && let Some(element) = args.first().and_then(TypeArg::inner)
                    {
                        parameter.ty = Some(element);
                        parameter.erasure = parameter_erasure_name(db, reader.view, element);
                    }
                    parameter
                })
                .collect(),
            _ => Box::default(),
        };
        let ty = if property {
            decl.kotlin_return_type(index)
                .or_else(|| decl.member_type_ref(db, index))
                .and_then(|r| read(&r))
        } else {
            match signature.as_ref().and_then(|s| s.ret.as_ref()) {
                Some(written) => read(written),
                None => Some(crate::kotlin_view::unit_type(db, reader.view)),
            }
        };
        let (is_final, is_abstract) = modality.unwrap_or((
            member.modifiers.contains(Modifiers::FINAL),
            member.modifiers.contains(Modifiers::ABSTRACT),
        ));
        out.push(TableMember {
            owner: reader.owner,
            index,
            name,
            property,
            is_var: matches!(member.kind, MemberDeclKind::Property { is_var: true, .. }),
            suspend: member.modifiers.contains(Modifiers::SUSPEND),
            is_override: false,
            is_final,
            is_abstract,
            is_java: reader.java,
            in_interface: interface,
            mapped: reader.mapped,
            from_any: false,
            inaccessible: false,
            package_private: member.visibility == Visibility::PackagePrivate,
            receivers,
            extension,
            parameters,
            ty,
            method_owner,
            type_parameters: type_params.len() as u16,
        });
    }
}
