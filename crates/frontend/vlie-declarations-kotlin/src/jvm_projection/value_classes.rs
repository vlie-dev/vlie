// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The Kotlin/JVM value-class ABI. The compiler hashes a descriptor written
//! with Kotlin names before erasure. Only the first five digest bytes are
//! part of the method name.

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use md5::{Digest, Md5};
use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_salsa::{Db, DeclOrigin, FqName, SourceFile, TypeId};

use vlie_declaration_types::DeclKind;
use vlie_item_tree::item_tree::{ItemTree, Modifiers, Name, Nullability, TypeRef, WildcardBound};

use super::wildcards::MappingScope;

type ClassResolver =
    for<'db> fn(&'db dyn Db, vlie_declaration_index::TypeScope<'_, 'db>, &TypeRef) -> Option<TypeId<'db>>;

pub(super) struct ValueClasses<'a> {
    db: &'a dyn Db,
    file: vlie_salsa::FileId,
    view: vlie_declaration_index::ClassViewKey<'a>,
    package: SmolStr,
    resolve: ClassResolver,
}

impl<'a> ValueClasses<'a> {
    pub(super) fn new(db: &'a dyn Db, file: SourceFile, tree: &ItemTree) -> Self {
        Self::with_resolver_inner(db, file, tree, vlie_declaration_index::declaration_resolver::class_named)
    }

    #[cfg(test)]
    pub(super) fn with_resolver(
        db: &'a dyn Db,
        file: SourceFile,
        tree: &ItemTree,
        resolve: ClassResolver,
    ) -> Self {
        Self::with_resolver_inner(db, file, tree, resolve)
    }

    fn with_resolver_inner(
        db: &'a dyn Db,
        file: SourceFile,
        tree: &ItemTree,
        resolve: ClassResolver,
    ) -> Self {
        let file_id = file.file_id(db);
        let package: SmolStr = tree
            .package
            .as_ref()
            .map(|p| {
                p.segments()
                    .iter()
                    .map(Name::as_str)
                    .collect::<Vec<_>>()
                    .join(".")
                    .into()
            })
            .unwrap_or_default();
        Self {
            db,
            file: file_id,
            view: vlie_declaration_index::ClassViewKey::of_file(db, file_id).declared(),
            package,
            resolve,
        }
    }

    fn resolve_class(&self, scope: &MappingScope<'_>, ty: &TypeRef) -> Option<TypeId<'a>> {
        let enclosing: Vec<TypeId<'a>> = (1..=scope.class_scope.len())
            .rev()
            .map(|len| {
                let class_path: Box<[SmolStr]> = scope.class_scope[..len]
                    .iter()
                    .map(|n| SmolStr::new(n.as_str()))
                    .collect();
                TypeId::new(
                    self.db,
                    DeclOrigin::Source(self.file),
                    FqName::new(self.package.clone(), class_path),
                )
            })
            .collect();
        (self.resolve)(
            self.db,
            vlie_declaration_index::TypeScope::in_classes(self.db, self.file, &enclosing),
            ty,
        )
    }

    /// Declaration-site variance of every type parameter of `owner`, read from
    /// its Kotlin declaration (source or binary) without invoking JVM
    /// projection. Resolved once per parameterized type use.
    pub(super) fn type_param_variances(
        &self,
        scope: &MappingScope<'_>,
        owner: &TypeRef,
    ) -> Option<Vec<Option<WildcardBound>>> {
        let tid = self.resolve_class(scope, owner)?;
        let params = vlie_declaration_index::type_decl_in(self.db, self.view, tid).type_params(self.db);
        Some(
            params
                .iter()
                .map(|param| match param.variance {
                    vlie_item_tree::Variance::Covariant => Some(WildcardBound::Extends),
                    vlie_item_tree::Variance::Contravariant => Some(WildcardBound::Super),
                    vlie_item_tree::Variance::Invariant => None,
                })
                .collect(),
        )
    }

    /// Whether `ty` names a final class whose JVM covariant wildcard
    /// (`? extends T`) kotlinc suppresses by default. Interfaces, enums,
    /// annotations, open/abstract/sealed classes, and unresolved types return
    /// `false`.
    pub(super) fn is_final_class(&self, scope: &MappingScope<'_>, ty: &TypeRef) -> bool {
        let Some(tid) = self.resolve_class(scope, ty) else {
            return false;
        };
        let decl = vlie_declaration_index::type_decl_in(self.db, self.view, tid);
        match decl.kind(self.db) {
            DeclKind::Interface
            | DeclKind::FunInterface
            | DeclKind::AnnotationDecl
            | DeclKind::Enum
            | DeclKind::Error => false,
            DeclKind::Object
            | DeclKind::CompanionObject
            | DeclKind::ValueClass
            | DeclKind::Record => true,
            DeclKind::Class => {
                let mods = decl.modifiers(self.db);
                if mods.contains(Modifiers::FINAL) {
                    return true;
                }
                let non_final = Modifiers::OPEN | Modifiers::ABSTRACT | Modifiers::SEALED;
                if mods.0 & non_final.0 != 0 {
                    return false;
                }
                vlie_declaration_index::declaring_language(self.db, self.view, tid)
                    == Some(vlie_salsa::Language::Kotlin)
            }
        }
    }

    fn lookup(&self, scope: &MappingScope<'_>, ty: &TypeRef) -> Option<(String, TypeRef, bool)> {
        let ty = ty.unannotated();
        let TypeRef::Named {
            qualifier,
            name,
            type_args,
            nullable,
            ..
        } = ty
        else {
            return None;
        };
        if qualifier.is_empty() && type_args.is_empty() && scope.is_type_param(name) {
            return None;
        }
        let tid = self.resolve_class(scope, ty)?;
        let inner =
            vlie_declaration_index::type_decl_in(self.db, self.view, tid).value_class_representation(self.db)?;
        let fq_name = tid.fqn_ref(self.db).display();
        Some((fq_name, inner, *nullable == Nullability::Nullable))
    }

    pub(super) fn unbox(&self, scope: &MappingScope<'_>, original: &TypeRef) -> Option<TypeRef> {
        let mut current = None;
        let mut seen = FxHashSet::default();
        let empty_scope = MappingScope {
            class_scope: &[],
            type_params: &[],
        };
        while let Some((name, inner, false)) = match &current {
            None => self.lookup(scope, original),
            Some(ty) => self.lookup(&empty_scope, ty),
        } {
            if !seen.insert(name) {
                return None;
            }
            current = Some(inner);
        }
        current
    }

    pub(super) fn suffix<'t>(
        &self,
        scope: &MappingScope<'_>,
        params: impl Iterator<Item = &'t TypeRef>,
        result: Option<&TypeRef>,
    ) -> Option<String> {
        let mut descriptor = String::new();
        let mut mangle = false;
        for param in params {
            if let Some((name, _, nullable)) = self.lookup(scope, param) {
                // A Result parameter alone keeps Continuation.resumeWith
                // callable by name, but contributes to a mangled signature.
                mangle |= name != "kotlin.Result";
                descriptor.push('L');
                descriptor.push_str(&name);
                if nullable {
                    descriptor.push('?');
                }
                descriptor.push(';');
            } else {
                descriptor.push('_');
            }
        }
        if let Some((name, _, nullable)) = result.and_then(|t| self.lookup(scope, t)) {
            mangle = true;
            descriptor.push_str(":L");
            descriptor.push_str(&name);
            if nullable {
                descriptor.push('?');
            }
            descriptor.push(';');
        }
        mangle.then(|| URL_SAFE_NO_PAD.encode(&Md5::digest(descriptor.as_bytes())[..5]))
    }
}
