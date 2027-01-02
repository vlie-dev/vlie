// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Reads the members one supertype declares into table entries.

use super::*;

/// How the signatures of one declaring type resolve.
pub(super) struct Reader<'a, 'db> {
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
    imports: Option<Arc<vlie_name_resolution::FileImportMap<'db>>>,
    class_names: &'a [(&'a str, u16)],
    arguments: Vec<Type<'db>>,
    outer: Option<Type<'db>>,
    java: bool,
    mapped: bool,
}

impl<'db> Reader<'_, 'db> {
    fn read(
        &self,
        reference: &TypeRef,
        method_names: &[(&str, u16)],
        method_owner: Option<TypeId<'db>>,
    ) -> Option<Type<'db>> {
        let ty = self.declared(reference, method_names, method_owner);
        self.seen_from_kotlin(ty)
    }

    /// The type parameters a member writes, each with its `bounds`.
    fn type_parameters<'a>(
        &self,
        bounds: impl Iterator<Item = &'a [TypeRef]>,
        method_names: &[(&str, u16)],
        method_owner: Option<TypeId<'db>>,
    ) -> Box<[TableTypeParameter<'db>]> {
        bounds
            .map(|bounds| TableTypeParameter {
                bounds: bounds
                    .iter()
                    .map(|bound| self.read(bound, method_names, method_owner))
                    .collect(),
            })
            .collect()
    }

    /// The parameter `written`, its erasure taken before Kotlin reads it.
    fn parameter(
        &self,
        written: &TypeRef,
        method_names: &[(&str, u16)],
        method_owner: Option<TypeId<'db>>,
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
        method_owner: Option<TypeId<'db>>,
    ) -> Type<'db> {
        let db = self.db;
        let enclosing = Some((self.class_names, self.owner));
        let (names, owner) = match method_owner {
            Some(method_owner) => (method_names, method_owner),
            None => (&[][..], self.owner),
        };
        let ty = match self.imports.as_deref() {
            Some(imports) => {
                resolve_type_ref_with_type_params(db, imports, reference, names, owner, enclosing)
            }
            None => resolve_classfile_type_ref(db, self.view, reference, names, owner, enclosing),
        };
        let ty = substitute_owner_type_params(db, self.owner, ty, &self.arguments, None);
        vlie_type_hierarchy::type_resolve::substitute_enclosing(db, self.outer, ty)
    }

    fn seen_from_kotlin(&self, ty: Type<'db>) -> Option<Type<'db>> {
        let db = self.db;
        let ty = vlie_type_views::platform_reading::canonicalize_type_in_view(db, self.view, ty);
        let ty = if self.java {
            ty.with_nullability_stripped(db)
        } else {
            ty
        };
        (!ty.has_infer_var(db)
            && vlie_type_views::kotlin_view::type_is_known_for_comparison(db, ty))
        .then_some(ty)
    }
}

/// The functions and properties of `owner` a subclass can see, `owner`'s
/// type variables taking `arguments` and enclosing instance classes taking
/// `outer`.
pub(super) fn read_members<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
    arguments: &[Type<'db>],
    outer: Option<Type<'db>>,
) -> SupertypeMembers<'db> {
    let decl = vlie_declaration_index::type_decl_in(db, view, owner);
    let interface = matches!(
        decl.kind(db),
        DeclKind::Interface | DeclKind::FunInterface | DeclKind::AnnotationDecl
    );
    let java = vlie_declaration_index::declaring_language(db, view, owner) == Some(Language::Java);
    let mut result = SupertypeMembers {
        members: Vec::new(),
        complete: decl.kind(db) != DeclKind::Error,
        java,
        interface,
    };
    let imports = match owner.origin(db) {
        DeclOrigin::Source(file) => db
            .lookup_file(file)
            .map(|file| vlie_name_resolution::file_import_map(db, file)),
        _ => None,
    };
    let class_type_params = decl.type_params(db);
    let class_names: Vec<(&str, u16)> = class_type_params
        .iter()
        .enumerate()
        .map(|(i, p)| (p.name.as_str(), i as u16))
        .collect();
    let reader = Reader {
        db,
        view,
        owner,
        imports,
        class_names: &class_names,
        arguments: arguments.to_vec(),
        outer,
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
                    vlie_item_tree::MemberItem::Method(f) => {
                        if f.visibility == Visibility::Private
                            || f.modifiers.contains(Modifiers::STATIC)
                        {
                            continue;
                        }
                        match source_function(&reader, index, f, interface) {
                            Some(member) => result.members.push(member),
                            None => result.complete = false,
                        }
                    }
                    vlie_item_tree::MemberItem::Property(p) => {
                        if p.visibility == Visibility::Private {
                            continue;
                        }
                        match source_property(&reader, index, p, interface) {
                            Some(member) => result.members.push(member),
                            None => result.complete = false,
                        }
                    }
                    _ => {}
                }
            }
        }
        DeclOrigin::Bytecode => {
            result.complete &= decl.companion_fact(db) != CompanionFact::Unknown;
            if !read_class_file(&reader, &decl, interface, &mut result.members) {
                result.complete = false;
            }
        }
        // A builtin no library declares has a model without members, and a
        // local or anonymous class is no supertype a Kotlin class can name
        // from outside its body.
        _ => result.complete = false,
    }
    // An annotation's elements are the final values of its constructor, so
    // naming one as a supertype leaves nothing to implement.
    if decl.kind(db) == DeclKind::AnnotationDecl {
        for member in &mut result.members {
            member.is_abstract = false;
            member.is_final = true;
        }
    }
    result
}

fn source_function<'db>(
    reader: &Reader<'_, 'db>,
    index: u32,
    f: &vlie_item_tree::FunctionItem,
    interface: bool,
) -> Option<TableMember<'db>> {
    let db = reader.db;
    let method_owner = if f.type_params.is_empty() {
        None
    } else {
        Some(vlie_hir_queries::method_type_param_owner_in_view(
            db,
            reader.view,
            reader.owner,
            index,
        )?)
    };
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
        None => Some(vlie_type_views::kotlin_view::unit_type(db, reader.view)),
    };
    let modifiers = f.modifiers;
    let is_abstract = modifiers.contains(Modifiers::ABSTRACT)
        || interface && !f.has_body && !modifiers.contains(Modifiers::DEFAULT);
    Some(TableMember {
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
        delegates: None,
        method_owner,
        type_parameters: reader.type_parameters(
            f.type_params.iter().map(|p| &p.bounds[..]),
            &method_names,
            method_owner,
        ),
    })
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
    reader: &Reader<'_, 'db>,
    index: u32,
    p: &vlie_item_tree::PropertyItem,
    interface: bool,
) -> Option<TableMember<'db>> {
    let db = reader.db;
    let method_owner = if p.type_params.is_empty() {
        None
    } else {
        Some(vlie_hir_queries::method_type_param_owner_in_view(
            db,
            reader.view,
            reader.owner,
            index,
        )?)
    };
    let names: Vec<(&str, u16)> = p
        .type_params
        .iter()
        .enumerate()
        .map(|(i, p)| (p.name.as_str(), i as u16))
        .collect();
    let read = |r: &TypeRef| reader.read(r, &names, method_owner);
    let modifiers = p.modifiers;
    Some(TableMember {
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
        delegates: None,
        method_owner,
        type_parameters: reader.type_parameters(
            p.type_params.iter().map(|p| &p.bounds[..]),
            &names,
            method_owner,
        ),
    })
}

fn read_class_file<'db>(
    reader: &Reader<'_, 'db>,
    decl: &vlie_declaration_index::TypeDecl,
    interface: bool,
    out: &mut Vec<TableMember<'db>>,
) -> bool {
    let db = reader.db;
    let mut complete = true;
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
        let signature = (!property)
            .then(|| declared_signature(db, reader.view, reader.owner, index))
            .flatten();
        let property_type_params: Vec<(String, Box<[TypeRef]>)> = if property {
            decl.kotlin_type_parameters(index)
                .unwrap_or_default()
                .into_iter()
                .map(|tp| (tp.name.to_string(), tp.bounds))
                .collect()
        } else {
            Vec::new()
        };
        let type_params: &[(String, Box<[TypeRef]>)] = if property {
            &property_type_params
        } else {
            signature
                .as_ref()
                .map(|s| s.type_params.as_slice())
                .unwrap_or_default()
        };
        let method_owner = if type_params.is_empty() {
            None
        } else {
            let Some(owner) = vlie_hir_queries::method_type_param_owner_in_view(
                db,
                reader.view,
                reader.owner,
                index,
            ) else {
                complete = false;
                continue;
            };
            Some(owner)
        };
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
        if !property && signature.is_none() {
            complete = false;
            continue;
        }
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
                    // Metadata can write a `vararg` parameter as its array
                    // (both reference `Array<T>` and primitive `IntArray`).
                    if vararg
                        && element.is_none()
                        && let Some(ty) = parameter.ty
                        && let Some(element) =
                            vlie_type_views::kotlin_view::array_element(db, reader.view, ty)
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
                None => Some(vlie_type_views::kotlin_view::unit_type(db, reader.view)),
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
            delegates: None,
            method_owner,
            type_parameters: reader.type_parameters(
                type_params.iter().map(|(_, bounds)| &bounds[..]),
                &names,
                method_owner,
            ),
        });
    }
    complete
}
