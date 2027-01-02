// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Approximation of captured and anonymous types: where each position of a
//! type goes, how recursive captures end, which way a variable's type goes,
//! and when the captured type stays.

mod contradiction;
mod declaration;
mod recursion;
mod solving;
mod step;
mod variable;

use vlie_declaration_index::ClassViewKey;
use vlie_inference_constraints::bounds::{Bound, BoundSource};
use vlie_inference_constraints::{
    CompletionMode, InferencePolicy, InferenceSession, KotlinCompletionMode,
};
use vlie_inference_constraints_kotlin::{KotlinPolicy, approximate_exit_captures};
use vlie_salsa::{DeclOrigin, FileId, FqName, TestDb, TypeId};
use vlie_type_model::{
    CaptureSite, InferVarFlavour, InferVarId, Nullability, Type, TypeArg, TypeKind,
};

/// The classes most tests approximate types of.
const CLASSES: &str = "
    open class Animal
    class Dog : Animal()
    class Cat : Animal()
    class Box<T>
    class Key<K>
    class Pair<A, B>
    class Producer<out T>
    class Consumer<in T>
    interface Self<S : Self<S>>
";

/// A sealed workspace of one Kotlin file with `source`.
pub(crate) fn kotlin(source: &str) -> (TestDb, FileId) {
    let mut db = TestDb::new();
    let (_, file) = db.add_kotlin(source);
    db.seal_workspace();
    (db, file)
}

/// The types of a fixture, as its file reads them.
#[derive(Copy, Clone)]
pub(crate) struct Types<'db> {
    pub(crate) db: &'db dyn vlie_salsa::Db,
    pub(crate) view: ClassViewKey<'db>,
}

impl<'db> Types<'db> {
    pub(crate) fn of((db, file): &'db (TestDb, FileId)) -> Self {
        let db = db.db();
        let view = ClassViewKey::of_file(db, *file);
        Self { db, view }
    }

    pub(crate) fn id(self, name: &str) -> TypeId<'db> {
        vlie_declaration_index::workspace_type_index(self.db).lookup("", name)[0]
    }

    /// A class no source declares.
    pub(crate) fn missing(self) -> TypeId<'db> {
        let name = FqName::from_segments("", &["Missing"]);
        TypeId::new(self.db, DeclOrigin::Error, name)
    }

    pub(crate) fn non_null(self, kind: TypeKind<'db>) -> Type<'db> {
        Type::new(self.db, kind, Nullability::NotNull)
    }

    pub(crate) fn applied<const N: usize>(
        self,
        base: TypeId<'db>,
        args: [TypeArg<'db>; N],
    ) -> Type<'db> {
        self.non_null(TypeKind::Applied {
            base,
            args: Box::new(args),
            outer: None,
        })
    }

    pub(crate) fn class(self, name: &str) -> Type<'db> {
        self.applied(self.id(name), [])
    }

    /// `name<ty>`.
    pub(crate) fn bare(self, name: &str, ty: Type<'db>) -> Type<'db> {
        self.applied(self.id(name), [TypeArg::Invariant(ty)])
    }

    /// `name<out ty>`.
    pub(crate) fn out(self, name: &str, ty: Type<'db>) -> Type<'db> {
        self.applied(self.id(name), [TypeArg::Covariant(ty)])
    }

    /// `name<in ty>`.
    pub(crate) fn in_(self, name: &str, ty: Type<'db>) -> Type<'db> {
        self.applied(self.id(name), [TypeArg::Contravariant(ty)])
    }

    /// `name<*>`.
    pub(crate) fn star(self, name: &str) -> Type<'db> {
        self.applied(self.id(name), [TypeArg::Star])
    }

    pub(crate) fn builtin(self, name: &str) -> Type<'db> {
        vlie_type_views::kotlin_view::builtin(self.db, self.view, name)
    }

    /// `ty?`.
    pub(crate) fn nullable(self, ty: Type<'db>) -> Type<'db> {
        Type::new(self.db, ty.kind(self.db).clone(), Nullability::Nullable)
    }

    /// `ty!`.
    pub(crate) fn platform(self, ty: Type<'db>) -> Type<'db> {
        Type::new(self.db, ty.kind(self.db).clone(), Nullability::Unknown)
    }

    pub(crate) fn any_nullable(self) -> Type<'db> {
        self.nullable(self.builtin("Any"))
    }

    pub(crate) fn nothing(self) -> Type<'db> {
        Type::new_never(self.db, Nullability::NotNull)
    }

    pub(crate) fn array(self, elem: Type<'db>) -> Type<'db> {
        self.non_null(TypeKind::Array(elem))
    }

    /// `(param) -> ret`.
    pub(crate) fn function(self, param: Type<'db>, ret: Type<'db>) -> Type<'db> {
        self.non_null(TypeKind::Function {
            receiver: None,
            params: Box::new([param]),
            ret,
            suspend: false,
        })
    }

    pub(crate) fn both(self, first: Type<'db>, second: Type<'db>) -> Type<'db> {
        self.non_null(TypeKind::Intersection(Box::new([first, second])))
    }

    pub(crate) fn flexible(self, lower: Type<'db>, upper: Type<'db>) -> Type<'db> {
        self.non_null(TypeKind::Flexible { lower, upper })
    }

    /// The capture of the argument of `owner` in the call argument `slot`.
    pub(crate) fn capture(
        self,
        owner: TypeId<'db>,
        slot: u16,
        upper: Type<'db>,
        lower: Option<Type<'db>>,
    ) -> Type<'db> {
        self.non_null(TypeKind::Captured {
            owner,
            index: 0,
            upper,
            lower,
            site: CaptureSite::Argument(slot),
            siblings: Box::default(),
        })
    }

    /// The capture of `Box<out upper>`.
    fn captured_out(self, upper: Type<'db>) -> Type<'db> {
        self.capture(self.id("Box"), 0, upper, None)
    }

    /// The capture of `Box<in lower>`.
    fn captured_in(self, lower: Type<'db>) -> Type<'db> {
        self.capture(self.id("Box"), 1, self.any_nullable(), Some(lower))
    }

    /// The approximation to a supertype, as where a completed call's type
    /// leaves the call.
    fn to_super(self, ty: Type<'db>) -> Type<'db> {
        approximate_exit_captures(self.db, self.view, ty)
    }

    /// The approximation to a subtype, as for a variable that no lower bound
    /// resolves and no bound keeps captured.
    fn to_sub(self, ty: Type<'db>) -> Type<'db> {
        let mut call = Call::new(self);
        let t = call.var();
        call.approximate(t, ty)
    }
}

/// One call's constraint system.
pub(crate) struct Call<'db> {
    types: Types<'db>,
    pub(crate) session: InferenceSession<'db>,
}

impl<'db> Call<'db> {
    pub(crate) fn new(types: Types<'db>) -> Self {
        let mut session = InferenceSession::new(types.view);
        session.nullable_occurrences = true;
        Self { types, session }
    }

    pub(crate) fn var(&mut self) -> InferVarId {
        self.session.new_var(InferVarFlavour::Invocation)
    }

    pub(crate) fn ty(&self, var: InferVarId) -> Type<'db> {
        self.session.var_type(self.types.db, var)
    }

    /// Takes `bounds` of `var` into the system.
    pub(crate) fn bound<const N: usize>(&mut self, var: InferVarId, bounds: [Bound<'db>; N]) {
        for bound in bounds {
            self.session.push_bound(var, bound);
        }
        self.session.incorporate(self.types.db, &KotlinPolicy);
    }

    pub(crate) fn approximate(&self, var: InferVarId, ty: Type<'db>) -> Type<'db> {
        let var = self.session.var(var).expect("a variable of the session");
        KotlinPolicy.approximate(self.types.db, &self.session, var, ty)
    }

    /// Solves the whole system and gives what `var` is.
    pub(crate) fn solve(&mut self, var: InferVarId) -> Option<Type<'db>> {
        let mode = CompletionMode::Kotlin(KotlinCompletionMode::Full);
        self.session.solve(self.types.db, &KotlinPolicy, mode);
        self.session.var(var).and_then(|var| var.instantiation)
    }
}

pub(crate) fn lower(ty: Type<'_>) -> Bound<'_> {
    Bound::lower(ty, BoundSource::Argument(0))
}

pub(crate) fn upper(ty: Type<'_>) -> Bound<'_> {
    Bound::upper(ty, BoundSource::Argument(1))
}

pub(crate) fn equal(ty: Type<'_>) -> Bound<'_> {
    Bound::equal(ty, BoundSource::Argument(2))
}

pub(crate) fn declared(ty: Type<'_>) -> Bound<'_> {
    Bound::upper(ty, BoundSource::DeclaredBound)
}
