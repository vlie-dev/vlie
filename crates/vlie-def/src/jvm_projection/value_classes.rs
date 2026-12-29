// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The Kotlin/JVM value-class ABI. The compiler hashes a descriptor written
//! with Kotlin names before erasure. Only the first five digest bytes are
//! part of the method name.

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use md5::{Digest, Md5};
use rustc_hash::FxHashSet;
use vlie_salsa::{Db, SourceFile};

use super::{Nullability, TypeRef};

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
        let fqn = tid.fqn(self.db);
        let name = if fqn.package.is_empty() {
            fqn.class_path.join(".")
        } else {
            fqn.display()
        };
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
