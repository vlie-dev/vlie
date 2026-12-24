// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The receivers that the Kotlin lambdas around the cursor make implicit,
//! as inference typed them.

use vlie_salsa::{Db, SourceFile, TypeId};
use vlie_types::{Nullability, Type, TypeKind};

use crate::cursor_scope::CursorScope;
use crate::implementation::class_of;
use crate::navigation::view_of;

/// The receiver of one function literal around the cursor.
#[derive(Copy, Clone, Debug)]
pub(super) struct Receiver<'db> {
    /// Its type.
    pub(super) ty: Type<'db>,
    /// The class whose members a bare name reaches through it, `None` for a
    /// nullable receiver, whose members need `?.`.
    pub(super) class: Option<TypeId<'db>>,
}

/// The implicit receivers of the function literals around the cursor.
#[derive(Default)]
pub(super) struct LambdaReceivers<'db> {
    /// Innermost first, without those a `@DslMarker` hides.
    pub(super) in_force: Vec<Receiver<'db>>,
    /// The DSL markers of those receivers, which also hide the receivers of
    /// the classes further out that share one.
    pub(super) markers: Vec<TypeId<'db>>,
}

impl<'db> LambdaReceivers<'db> {
    /// The receivers in force at `cursor`, those around the class its body
    /// is a member of included.
    pub(super) fn at(db: &'db dyn Db, file: SourceFile, cursor: &CursorScope<'db>) -> Self {
        let mut types = Vec::new();
        let inference = vlie_infer::inference(db, cursor.func);
        types.extend(
            cursor
                .body
                .scopes
                .lambda_scopes(cursor.scope)
                .filter_map(|scope| inference.lambda_receiver(scope)),
        );
        let mut inner = cursor.func;
        while let Some(site) = vlie_resolve::capture_site(db, inner) {
            let inference = vlie_infer::inference(db, site.owner);
            types.extend(
                site.body
                    .scopes
                    .lambda_scopes(site.scope)
                    .filter_map(|scope| inference.lambda_receiver(scope)),
            );
            inner = site.owner;
        }

        let mut found = Self::default();
        for ty in types {
            let class = receiver_class(db, file, ty);
            let markers = class.map(|class| vlie_resolve::dsl_markers_of(db, file, class));
            let markers = markers.as_deref().unwrap_or_default();
            if found.hides(markers) {
                continue;
            }
            found.markers.extend_from_slice(markers);
            let nullable = ty.nullability(db) == Nullability::Nullable;
            found.in_force.push(Receiver {
                ty,
                class: class.filter(|_| !nullable),
            });
        }
        found
    }

    /// Whether a receiver with `markers` is hidden by a nearer one.
    pub(super) fn hides(&self, markers: &[TypeId<'db>]) -> bool {
        markers.iter().any(|marker| self.markers.contains(marker))
    }
}

/// The class of a value of type `ty`.
fn receiver_class<'db>(db: &'db dyn Db, file: SourceFile, ty: Type<'db>) -> Option<TypeId<'db>> {
    match ty.kind(db) {
        TypeKind::Primitive(primitive) => {
            vlie_def::kotlin_builtin_type_id_in_view(db, view_of(db, file), primitive.kotlin_name())
        }
        _ => class_of(db, ty),
    }
}
