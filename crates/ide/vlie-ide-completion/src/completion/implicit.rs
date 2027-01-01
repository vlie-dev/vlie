// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The receivers that the Kotlin lambdas around the cursor make implicit,
//! as inference typed them.

use vlie_salsa::{Db, SourceFile, TypeId};
use vlie_type_model::{Nullability, Type};

use super::receiver::member_classes;
use crate::cursor_scope::CursorScope;
use crate::navigation::view_of;

/// The receiver of one function literal around the cursor.
#[derive(Clone, Debug)]
pub(super) struct Receiver<'db> {
    /// Its type.
    pub(super) ty: Type<'db>,
    /// The classes whose members a bare name reaches through it, none for a
    /// nullable receiver, whose members need `?.`.
    pub(super) classes: Vec<TypeId<'db>>,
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
        let inference = vlie_inference_bodies::inference(db, cursor.func);
        types.extend(
            cursor
                .body
                .scopes
                .lambda_scopes(cursor.scope)
                .filter_map(|scope| inference.lambda_receiver(scope)),
        );
        let mut inner = cursor.func;
        while let Some(site) = vlie_name_resolution::capture_site(db, inner) {
            let inference = vlie_inference_bodies::inference(db, site.owner);
            types.extend(
                site.body
                    .scopes
                    .lambda_scopes(site.scope)
                    .filter_map(|scope| inference.lambda_receiver(scope)),
            );
            inner = site.owner;
        }

        let view = view_of(db, file);
        let mut found = Self::default();
        for ty in types {
            let mut classes = member_classes(db, view, ty);
            let markers: Vec<TypeId<'db>> = classes
                .iter()
                .flat_map(|&class| vlie_name_resolution::dsl_markers_of(db, file, class).to_vec())
                .collect();
            if found.hides(&markers) {
                continue;
            }
            found.markers.extend(markers);
            if ty.nullability(db) == Nullability::Nullable {
                classes.clear();
            }
            found.in_force.push(Receiver { ty, classes });
        }
        found
    }

    /// Whether a receiver with `markers` is hidden by a nearer one.
    pub(super) fn hides(&self, markers: &[TypeId<'db>]) -> bool {
        markers.iter().any(|marker| self.markers.contains(marker))
    }
}
