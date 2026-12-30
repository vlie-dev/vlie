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

use super::wildcards::MappingScope;
use super::{DeclKind, Modifiers, Name, Nullability, TypeRef, WildcardBound};

pub(super) struct ValueClasses<'a> {
    db: &'a dyn Db,
    file: vlie_salsa::FileId,
}

impl<'a> ValueClasses<'a> {
    pub(super) fn new(db: &'a dyn Db, file: SourceFile) -> Self {
        Self {
            db,
            file: file.file_id(db),
        }
    }

    fn resolve_class(&self, scope: &MappingScope<'_>, ty: &TypeRef) -> Option<TypeId<'a>> {
        let pkg = SmolStr::from(
            scope
                .package
                .iter()
                .map(Name::as_str)
                .collect::<Vec<_>>()
                .join("."),
        );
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
                    FqName::new(pkg.clone(), class_path),
                )
            })
            .collect();
        crate::declaration_resolver::class_named(
            self.db,
            crate::TypeScope::in_classes(self.db, self.file, &enclosing),
            ty,
        )
    }

    /// Declaration-site variance of the `index`-th type parameter of `owner`,
    /// read from its Kotlin declaration (source or binary) without invoking
    /// JVM projection.
    pub(super) fn type_param_variance(
        &self,
        scope: &MappingScope<'_>,
        owner: &TypeRef,
        index: usize,
    ) -> Option<WildcardBound> {
        let tid = self.resolve_class(scope, owner)?;
        let view = crate::ClassViewKey::of_file(self.db, self.file).declared();
        let param = crate::type_decl_in(self.db, view, tid)
            .type_params(self.db)
            .get(index)?
            .variance;
        match param {
            crate::Variance::Covariant => Some(WildcardBound::Extends),
            crate::Variance::Contravariant => Some(WildcardBound::Super),
            crate::Variance::Invariant => None,
        }
    }

    /// Whether `ty` names a final class whose JVM covariant wildcard
    /// (`? extends T`) kotlinc suppresses by default. Interfaces, enums,
    /// annotations, open/abstract/sealed classes, and unresolved types return
    /// `false`.
    pub(super) fn is_final_class(&self, scope: &MappingScope<'_>, ty: &TypeRef) -> bool {
        let Some(tid) = self.resolve_class(scope, ty) else {
            return false;
        };
        let view = crate::ClassViewKey::of_file(self.db, self.file).declared();
        let decl = crate::type_decl_in(self.db, view, tid);
        match decl.kind(self.db) {
            DeclKind::Interface
            | DeclKind::FunInterface
            | DeclKind::AnnotationDecl
            | DeclKind::Enum
            | DeclKind::TypeAlias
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
                crate::declaring_language(self.db, view, tid) == Some(vlie_salsa::Language::Kotlin)
            }
        }
    }

    fn lookup(&self, ty: &TypeRef) -> Option<(String, TypeRef, bool)> {
        let ty = ty.unannotated();
        let TypeRef::Named { nullable, .. } = ty else {
            return None;
        };
        let tid = crate::declaration_resolver::class_named(
            self.db,
            crate::TypeScope::in_classes(self.db, self.file, &[]),
            ty,
        )?;
        let view = crate::ClassViewKey::of_file(self.db, self.file).declared();
        let inner = crate::type_decl_in(self.db, view, tid).value_class_representation(self.db)?;
        let name = tid.fqn_ref(self.db).display();
        Some((name, inner, *nullable == Nullability::Nullable))
    }

    pub(super) fn unbox(&self, original: &TypeRef) -> Option<TypeRef> {
        let mut current = None;
        let mut seen = FxHashSet::default();
        while let Some((name, inner, false)) = self.lookup(current.as_ref().unwrap_or(original)) {
            if !seen.insert(name) {
                return None;
            }
            current = Some(inner);
        }
        current
    }

    pub(super) fn suffix<'t>(
        &self,
        params: impl Iterator<Item = &'t TypeRef>,
        result: Option<&TypeRef>,
    ) -> Option<String> {
        let mut descriptor = String::new();
        let mut mangle = false;
        for param in params {
            if let Some((name, _, nullable)) = self.lookup(param) {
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
        if let Some((name, _, nullable)) = result.and_then(|t| self.lookup(t)) {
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
