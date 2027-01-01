// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How a method would relate to those of other classes by parameters that it
//! doesn't have yet, or in a package it isn't in yet.

use std::cell::OnceCell;

use super::*;

/// Whether a class that has both `sub` and the inherited `sup` would have one
/// in place of the other, or the language would refuse the two together. A
/// type that decides it and doesn't resolve counts as either, because the
/// caller refuses an edit that isn't known to be safe.
pub fn collide<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    sub: MemberId<'db>,
    sup: MemberId<'db>,
) -> bool {
    ClassReader::new(db, view, sub.owner).methods(sub, sup) != Match::Overloads
}

/// The subtypes of one class that have another supertype, each with its view.
type Joining<'db> =
    FxHashMap<TypeId<'db>, Vec<(vlie_declaration_index::ClassViewKey<'db>, TypeId<'db>)>>;

/// A method with the parameters of the signatures it would have: its own and
/// those of the overloads that the compiler generates for it.
pub struct ChangedMethod<'a, 'db> {
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    method: MemberId<'db>,
    signatures: &'a [Vec<TypeRef>],
    above: FxHashSet<TypeId<'db>>,
    joining: OnceCell<Joining<'db>>,
}

impl<'a, 'db> ChangedMethod<'a, 'db> {
    pub fn new(
        db: &'db dyn Db,
        view: vlie_declaration_index::ClassViewKey<'db>,
        method: MemberId<'db>,
        signatures: &'a [Vec<TypeRef>],
    ) -> Self {
        let owner = method.owner;
        let mut above: FxHashSet<_> = all_supertypes(db, view, owner).into_iter().collect();
        above.extend(implicit_any(db, view, owner));
        Self {
            db,
            view,
            method,
            signatures,
            above,
            joining: OnceCell::new(),
        }
    }

    /// Whether the method would collide with `other`, of a class related to
    /// its own that reads `view`, by one of the signatures `theirs`.
    pub fn collides(
        &self,
        view: vlie_declaration_index::ClassViewKey<'db>,
        other: MemberId<'db>,
        theirs: &[Vec<TypeRef>],
    ) -> bool {
        let owner = self.method.owner;
        if self.above.contains(&other.owner) {
            return self.collides_in((self.view, owner), other, theirs, true);
        }
        if all_supertypes(self.db, view, other.owner).contains(&owner) {
            return self.collides_in((view, other.owner), other, theirs, false);
        }
        // A class that inherits both relates them. Which of the two stands
        // for the other there makes no difference to a caller that refuses.
        self.joining()
            .get(&other.owner)
            .into_iter()
            .flatten()
            .any(|&class| {
                self.collides_in(class, other, theirs, true)
                    && self.collides_in(class, other, theirs, false)
            })
    }

    fn collides_in(
        &self,
        (view, class): (vlie_declaration_index::ClassViewKey<'db>, TypeId<'db>),
        other: MemberId<'db>,
        theirs: &[Vec<TypeRef>],
        below: bool,
    ) -> bool {
        let reader = ClassReader::new(self.db, view, class);
        // Each signature has its types in place of those that are declared.
        let read = |view, method, types: &[Vec<TypeRef>]| -> Vec<Function> {
            types
                .iter()
                .map(|declared| {
                    let mut function = Function::of(self.db, view, method);
                    function.declared.clone_from(declared);
                    function
                })
                .collect()
        };
        let own = read(self.view, self.method, self.signatures);
        let found = read(view, other, theirs);
        own.iter().any(|new| {
            found.iter().any(|old| {
                let (new, old) = ((self.method, new), (other, old));
                let (sub, sup) = if below { (new, old) } else { (old, new) };
                reader.functions(sub, sup) != Match::Overloads
            })
        })
    }

    fn joining(&self) -> &Joining<'db> {
        self.joining.get_or_init(|| {
            let mut joining = Joining::default();
            for sub in all_subtypes(self.db, self.method.owner) {
                self.db.unwind_if_revision_cancelled();
                let view = crate::references::declaring_view(self.db, sub).unwrap_or(self.view);
                for class in all_supertypes(self.db, view, sub) {
                    joining.entry(class).or_default().push((view, sub));
                }
            }
            joining
        })
    }
}
