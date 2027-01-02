// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The types and facts of a walk as an inference result may hold them: every
//! inference variable replaced by its solution, no transient capture, and the
//! entries in an order that no hash map decides.

use rustc_hash::FxHashMap;
use vlie_declaration_index::ClassViewKey;
use vlie_hir_queries::{
    Facts, ImplicitParam, InnerClass, Narrowing, SparseKey, SparseMap, WhenCase,
};
use vlie_inference_constraints::constraints::canonical_type_key;
use vlie_inference_flow_facts::cmp_narrow_target;
use vlie_salsa::Db;
use vlie_type_model::{InferVarId, Type};

use crate::utils::substitute_solved_infer_vars;

/// Turns the walk's types into published ones.
///
/// A callback may use its enclosing invocation's capture throughout
/// attribution. That capture is projected only here, after the call and its
/// callback have been checked together.
#[derive(Copy, Clone)]
pub(super) struct Publication<'a, 'db> {
    pub(super) db: &'db dyn Db,
    pub(super) view: ClassViewKey<'db>,
    pub(super) kotlin: bool,
    /// What the body's postponed variables stand for.
    pub(super) solved: &'a FxHashMap<InferVarId, Type<'db>>,
}

impl<'db> Publication<'_, 'db> {
    /// `ty` with each variable replaced by its solution, or by `Error` when
    /// it has none.
    pub(super) fn solve(&self, ty: Type<'db>) -> Type<'db> {
        substitute_solved_infer_vars(self.db, ty, self.solved)
    }

    fn publish(&self, ty: Type<'db>) -> Type<'db> {
        let ty = self.solve(ty);
        if self.kotlin && ty.has_transient_capture(self.db) {
            vlie_inference_constraints_kotlin::approximate_exit_captures(self.db, self.view, ty)
        } else {
            ty
        }
    }

    /// The published form of `ty`, an entry of the table `what`.
    pub(super) fn ground(&self, ty: Type<'db>, what: &str) -> Type<'db> {
        ground(self.db, self.publish(ty), what)
    }

    /// The published form of each type of the table `what`.
    pub(super) fn ground_map<K: SparseKey>(
        &self,
        types: FxHashMap<K, Type<'db>>,
        what: &str,
    ) -> SparseMap<K, Type<'db>> {
        SparseMap::from_entries(
            types
                .into_iter()
                .map(|(key, ty)| (key, self.ground(ty, what)))
                .collect(),
        )
    }

    /// The published form of `ty`, or `None` when it still holds solver
    /// state and so says nothing outside the body.
    pub(super) fn decided(&self, ty: Type<'db>) -> Option<Type<'db>> {
        let ty = self.publish(ty);
        (!ty.has_solver_state(self.db)).then_some(ty)
    }

    /// The published form of `fact`, `None` when its type isn't decided.
    pub(super) fn narrowing(&self, fact: Narrowing<'db>) -> Option<Narrowing<'db>> {
        Some(match fact {
            Narrowing::IsType(ty) => Narrowing::IsType(self.decided(ty)?),
            Narrowing::IsNotType(ty) => Narrowing::IsNotType(self.decided(ty)?),
            Narrowing::NotNull | Narrowing::Null | Narrowing::NotEqualTo(_) => fact,
        })
    }

    /// The facts of `facts` a result may hold, by place and then by fact.
    pub(super) fn facts(&self, facts: Facts<'db>) -> Facts<'db> {
        let mut entries: Vec<_> = facts
            .into_vec()
            .into_iter()
            .filter_map(|(target, fact)| {
                let fact = self.narrowing(fact)?;
                Some((narrowing_sort_key(self.db, &fact), target, fact))
            })
            .collect();
        entries.sort_by(|a, b| cmp_narrow_target(self.db, &a.1, &b.1).then_with(|| a.0.cmp(&b.0)));
        entries
            .into_iter()
            .map(|(_, target, fact)| (target, fact))
            .collect()
    }

    /// What `it` names, unknown when its type isn't decided.
    pub(super) fn implicit_param(&self, param: ImplicitParam<'db>) -> ImplicitParam<'db> {
        match param {
            ImplicitParam::Typed(ty) => self
                .decided(ty)
                .map_or(ImplicitParam::Unknown, ImplicitParam::Typed),
            ImplicitParam::Absent | ImplicitParam::Unknown => param,
        }
    }
}

fn narrowing_sort_key<'db>(db: &'db dyn Db, fact: &Narrowing<'db>) -> String {
    match fact {
        Narrowing::NotNull => "0".to_string(),
        Narrowing::Null => "1".to_string(),
        Narrowing::IsType(ty) => format!("2:{}", canonical_type_key(db, *ty)),
        Narrowing::IsNotType(ty) => format!("3:{}", canonical_type_key(db, *ty)),
        Narrowing::NotEqualTo(case) => match case {
            WhenCase::Boolean(value) => format!("4:bool:{value}"),
            WhenCase::Null => "4:null".to_string(),
            WhenCase::Class(class) => {
                format!("4:class:{:?}:{:?}", class.fqn(db), class.origin(db))
            }
            WhenCase::Enum(member) => format!(
                "4:enum:{:?}:{:?}:{}",
                member.owner.fqn(db),
                member.owner.origin(db),
                member.index
            ),
        },
    }
}

/// The entries of a table of a body's classes in a fixed order.
pub(super) fn in_class_order<T>(mut entries: Vec<(InnerClass, T)>) -> Box<[(InnerClass, T)]> {
    entries.sort_by_key(|(class, _)| match class {
        InnerClass::Anonymous(index) => (0, *index),
        InnerClass::Local(index) => (1, *index),
    });
    entries.into_boxed_slice()
}

/// `ty` as it may be stored in an `InferenceResult`: unchanged when it holds
/// no solver state, and `Error` otherwise, so a hover or a message never shows
/// an inference variable or a transient capture (REQ-2401, ADR-0872).
///
/// A debug build panics instead, because an escape is a defect in the walk
/// that let the type through, and the gold suite is where it should surface.
/// `what` names the table, for that message.
pub fn ground<'db>(db: &'db dyn Db, ty: Type<'db>, what: &str) -> Type<'db> {
    debug_assert!(
        !ty.has_solver_state(db),
        "{what} holds solver state at the fixup boundary: {:?} (SPC-0570 invariant 2)",
        ty.kind(db)
    );
    if !ty.has_solver_state(db) {
        return ty;
    }
    vlie_inference_interface::counters::record_escaped_solver_state();
    Type::new_error(db)
}
