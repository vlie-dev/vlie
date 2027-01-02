// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The facts one flow point knows, and how the walk's operations carry them
//! to the next one.

mod checkpoints;
mod continuations;
mod copies;
mod implications;
mod joins;
mod narrowed_types;
mod place_facts;
mod safe_calls;
mod soundness;
mod try_regions;

use vlie_declaration_index::ClassViewKey;
use vlie_hir_queries::PropertyReceiver;
use vlie_inference_flow_facts::{InferenceFlow, NarrowTarget, Narrowing, VariableImplications};
use vlie_salsa::{Db, DeclOrigin, FileId, FqName, TestDb, TypeId};
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

/// The same class hierarchy in one language: `Left` and `Right` extend
/// `Base`, `Both` extends `Base` and implements `Mark`, and `Leaf` extends
/// `Cell<Base>`.
pub struct Classes {
    fixture: TestDb,
    file: FileId,
}

impl Classes {
    pub fn kotlin() -> Self {
        let (mut fixture, file) = TestDb::single_kotlin(
            "open class Base\n\
             interface Mark\n\
             class Left : Base()\n\
             class Right : Base()\n\
             class Both : Base(), Mark\n\
             open class Cell<T>\n\
             class Leaf : Cell<Base>()\n",
        );
        fixture.seal_workspace();
        let file = file.file_id(fixture.db());
        Self { fixture, file }
    }

    pub fn java() -> Self {
        let (mut fixture, file) = TestDb::single_java(
            "class Base {}\n\
             interface Mark {}\n\
             class Left extends Base {}\n\
             class Right extends Base {}\n\
             class Both extends Base implements Mark {}\n\
             class Cell<T> {}\n\
             class Leaf extends Cell<Base> {}\n",
        );
        fixture.seal_workspace();
        let file = file.file_id(fixture.db());
        Self { fixture, file }
    }

    pub fn db(&self) -> &dyn Db {
        self.fixture.db()
    }

    pub fn view(&self) -> ClassViewKey<'_> {
        ClassViewKey::of_file(self.db(), self.file)
    }

    /// A flow at the entry of a body in this language.
    pub fn flow(&self) -> InferenceFlow<'_> {
        InferenceFlow::with_skeleton(self.db(), self.view(), std::sync::Arc::default())
    }

    fn class(&self, name: &str) -> TypeId<'_> {
        TypeId::new(
            self.db(),
            DeclOrigin::Source(self.file),
            FqName::from_segments("", &[name]),
        )
    }

    fn applied<'db>(
        &'db self,
        name: &str,
        args: Box<[TypeArg<'db>]>,
        nullability: Nullability,
    ) -> Type<'db> {
        let kind = TypeKind::Applied {
            base: self.class(name),
            args,
            outer: None,
        };
        Type::new(self.db(), kind, nullability)
    }

    pub fn with(&self, name: &str, nullability: Nullability) -> Type<'_> {
        self.applied(name, Box::default(), nullability)
    }

    /// The type `name`.
    pub fn of(&self, name: &str) -> Type<'_> {
        self.with(name, Nullability::NotNull)
    }

    /// The type `name?`.
    pub fn nullable(&self, name: &str) -> Type<'_> {
        self.with(name, Nullability::Nullable)
    }

    /// The type `Cell<argument>`.
    pub fn cell<'db>(&'db self, argument: Type<'db>) -> Type<'db> {
        self.applied(
            "Cell",
            Box::new([TypeArg::Invariant(argument)]),
            Nullability::NotNull,
        )
    }

    /// The type variable `T` of `Cell`.
    pub fn variable(&self, nullability: Nullability) -> Type<'_> {
        let kind = TypeKind::TypeParam {
            owner: self.class("Cell"),
            index: 0,
        };
        Type::new(self.db(), kind, nullability)
    }

    pub fn intersection<'db>(
        &'db self,
        parts: [Type<'db>; 2],
        nullability: Nullability,
    ) -> Type<'db> {
        let kind = TypeKind::Intersection(Box::new(parts));
        Type::new(self.db(), kind, nullability)
    }
}

/// An implicit receiver of a class that exists only by name.
fn receiver<'db>(db: &'db dyn Db, class: &str) -> PropertyReceiver<'db> {
    PropertyReceiver::Dispatch(TypeId::new(
        db,
        DeclOrigin::Error,
        FqName::from_segments("", &[class]),
    ))
}

/// The implication `true => place != null` of a Boolean value.
pub fn true_implies<'db>(place: &NarrowTarget<'db>) -> VariableImplications<'db> {
    VariableImplications {
        on_true: vec![(place.clone(), Narrowing::NotNull)],
        ..VariableImplications::default()
    }
}

/// Every fact in force, with the places in their published order.
fn all_facts<'db>(
    db: &'db dyn Db,
    flow: &InferenceFlow<'db>,
) -> Vec<(NarrowTarget<'db>, Narrowing<'db>)> {
    let mut facts: Vec<_> = flow.facts().collect();
    facts.sort_by(|(a, _), (b, _)| vlie_inference_flow_facts::cmp_narrow_target(db, a, b));
    facts
}

/// Run the two branches of an `if` and follow their join.
pub fn branch<'db>(
    flow: &mut InferenceFlow<'db>,
    then: impl FnOnce(&mut InferenceFlow<'db>),
    otherwise: impl FnOnce(&mut InferenceFlow<'db>),
) {
    flow.defer_continuation();
    then(flow);
    let exit = flow.freeze_point();
    flow.follow_continuation();
    otherwise(flow);
    flow.hold_continuation(exit);
    flow.join_continuation();
}
