// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Deterministic ordering of flow places.

use std::cmp::Ordering;

use smol_str::SmolStr;
use vlie_hir_queries::{
    FunctionLoc, ItemLoc, NarrowRoot, NarrowTarget, ParameterlessLambda, PropertyReceiver,
};
use vlie_salsa::{BodyOwner, Db, DeclOrigin, FileId, FqName, InnerStep, TypeId};

/// The source address of a body. Interned identities are numbered in the
/// order a session meets them, so no key holds one.
type BodyKey<'a> = (FileId, Option<&'a ItemLoc>, BodyOwner, &'a [InnerStep]);

fn body_key<'db>(db: &'db dyn Db, body: FunctionLoc<'db>) -> BodyKey<'db> {
    (
        body.file(db),
        body.item_loc(db),
        body.owner(db),
        body.inner(db),
    )
}

type ClassKey<'a> = (&'a FqName, &'a DeclOrigin);

fn class_key<'db>(db: &'db dyn Db, class: TypeId<'db>) -> ClassKey<'db> {
    (class.fqn_ref(db), class.origin_ref(db))
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum ReceiverKey<'a> {
    Dispatch(ClassKey<'a>),
    Classifier(ClassKey<'a>),
    Extension(BodyKey<'a>),
    Lambda(BodyKey<'a>, u32),
}

fn receiver_key<'db>(db: &'db dyn Db, receiver: PropertyReceiver<'db>) -> ReceiverKey<'db> {
    match receiver {
        PropertyReceiver::Dispatch(class) => ReceiverKey::Dispatch(class_key(db, class)),
        PropertyReceiver::Classifier(class) => ReceiverKey::Classifier(class_key(db, class)),
        PropertyReceiver::Extension(body) => ReceiverKey::Extension(body_key(db, body)),
        PropertyReceiver::Lambda { owner, scope } => {
            ReceiverKey::Lambda(body_key(db, owner), scope.into_raw().into_u32())
        }
    }
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum RootKey<'a> {
    Local(u32),
    Captured(BodyKey<'a>, u32),
    ImplicitOwn(u32),
    ImplicitEnclosing,
    Property(ReceiverKey<'a>, SmolStr),
    Receiver(ReceiverKey<'a>),
}

fn root_key<'db>(db: &'db dyn Db, place: &NarrowTarget<'db>) -> RootKey<'db> {
    match place.root() {
        NarrowRoot::Local(binding) => RootKey::Local(binding.into_raw().into_u32()),
        NarrowRoot::Captured { owner, binding } => {
            RootKey::Captured(body_key(db, owner), binding.into_raw().into_u32())
        }
        NarrowRoot::ImplicitIt(ParameterlessLambda::Own(lambda)) => {
            RootKey::ImplicitOwn(lambda.into_raw().into_u32())
        }
        NarrowRoot::ImplicitIt(ParameterlessLambda::Enclosing) => RootKey::ImplicitEnclosing,
        NarrowRoot::Property { receiver, name } => {
            RootKey::Property(receiver_key(db, receiver), name)
        }
        NarrowRoot::Receiver(receiver) => RootKey::Receiver(receiver_key(db, receiver)),
    }
}

/// Stable ordering of flow places for published facts and graph updates: the
/// places without a path before the others, each by its root.
pub fn cmp_narrow_target<'db>(
    db: &'db dyn Db,
    a: &NarrowTarget<'db>,
    b: &NarrowTarget<'db>,
) -> Ordering {
    let is_qualified = |place: &NarrowTarget<'db>| matches!(place, NarrowTarget::Qualified { .. });
    is_qualified(a)
        .cmp(&is_qualified(b))
        .then_with(|| root_key(db, a).cmp(&root_key(db, b)))
        .then_with(|| a.segments().cmp(b.segments()))
}
