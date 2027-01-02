// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What attribution knows of a method reference.

use smol_str::SmolStr;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TypeId;
use vlie_type_model::Type;

/// What JLS 15.12.2.1's and 15.13.1's arity rules read of a member a
/// reference may denote, from its one candidate as declared, whichever
/// origin declares it.
#[derive(Copy, Clone, Debug)]
pub struct MemberArity<'db> {
    /// The member's class and index.
    pub member: (TypeId<'db>, u32),
    /// How many parameters it declares.
    pub arity: usize,
    /// Whether it is variable arity.
    pub varargs: bool,
    /// Whether it is static; a constructor counts as either.
    pub is_static: Option<bool>,
    /// Whether the code the reference is written in may use it (JLS 6.6).
    pub accessible: bool,
}

/// The parameters an exact method reference's one method declares, when
/// each is a type no target changes, and the class the first parameter of
/// an unbound reference must reach.
#[derive(Clone, Debug)]
pub struct ExactMethodRef<'db> {
    /// The method's parameter types, in order.
    pub params: Box<[Type<'db>]>,
    /// For a reference `Type::instanceMethod`, the class whose instance the
    /// function type's first parameter supplies; `None` for a static method
    /// or a bound receiver.
    pub receiver: Option<Type<'db>>,
}

/// An exact reference's one method, read as a member of the type searched,
/// the receiver's type arguments substituted (JLS 15.13.1, 4.5.2).
#[derive(Clone, Debug)]
pub struct ExactMethod<'db> {
    /// Its parameter types and receiver, when each parameter is a type no
    /// function type changes.
    pub params: Option<ExactMethodRef<'db>>,
    /// Its result, when that is a type no function type changes.
    pub result: Option<Type<'db>>,
}

/// The lookup of one method reference (JLS 15.13.1), computed once where the
/// reference is attributed and read by every rule about it (ADR-0705):
/// whether it is exact, the members it may denote, its compile-time
/// declaration for a function type, and an exact reference's own parameter
/// and result types. It holds only what no function type changes; the
/// declaration for a function type is searched from it on demand, so nothing
/// one candidate's target decides is kept for another.
#[derive(Clone, Debug)]
pub struct ReferenceSite<'db> {
    /// The class searched for a single qualifier or the first contributing bound.
    pub tid: TypeId<'db>,
    /// Whether an expression supplies the receiver.
    pub bound: bool,
    /// The method's name, `new` for a constructor reference.
    pub name: SmolStr,
    /// The qualifier as written, including the symbolic receiver of T::m.
    pub self_ty: Type<'db>,
    /// The applied type or intersection searched for members.
    pub qualifier: Type<'db>,
    /// The members the reference may denote, see `method_ref_candidates`.
    pub candidates: Vec<ResolvedName<'db>>,
    /// What the arity rules read of each of `candidates` whose declaration
    /// can be read, in their order.
    pub arities: Vec<MemberArity<'db>>,
    /// Whether any of `arities` is accessible, in which case
    /// inaccessible candidates are excluded from the arity rules.
    pub any_accessible: bool,
    /// The one method of an exact reference; `None` for an inexact one.
    pub exact: Option<ExactMethod<'db>>,
}

/// The compile-time declaration a method reference has for one function type
/// (JLS 15.13.1).
#[derive(Copy, Clone, Debug)]
pub enum Declaration<'db> {
    /// The method the reference denotes.
    Found(TypeId<'db>, u32),
    /// No method of the name applies to the function type's parameters.
    Missing,
    /// An unbound reference's first search finds a method and its second
    /// finds one too, and neither of JLS 15.13.1's rules picks one: javac's
    /// `invalid.mref` with `ref.ambiguous`.
    Ambiguous,
}

impl<'db> Declaration<'db> {
    /// The method found, `None` when there is none or the searches disagree.
    pub fn found(self) -> Option<(TypeId<'db>, u32)> {
        match self {
            Declaration::Found(owner, index) => Some((owner, index)),
            Declaration::Missing | Declaration::Ambiguous => None,
        }
    }
}

/// The method a method reference denotes (JLS 15.13.1), as the function
/// type's parameters invoke it: its parameters, aligned with those past an
/// unbound reference's receiver, and its return type, both in the method's
/// own type parameters, owned by `owner`, with its class's type parameters
/// taken from the type it is a member of. Instantiated apart
/// (`ReferencedMethodOps::instantiate`) or, for an inexact reference
/// to a generic method in argument position, joined to the enclosing
/// invocation's solve (ADR-0652, JLS 18.2.1).
#[derive(Clone, Debug)]
pub struct ReferencedMethod<'db> {
    /// The owner of the method's type-parameter placeholders.
    pub owner: TypeId<'db>,
    /// Each of the method's own type parameters' declared bounds; empty for
    /// a method that isn't generic.
    pub declared_bounds: Vec<Vec<Type<'db>>>,
    /// The parameter types the function type's parameters meet, past the
    /// receiver of an unbound reference.
    pub params: Vec<Type<'db>>,
    /// The declared return type.
    pub ret: Type<'db>,
    /// The receiver an unbound reference's function type takes first.
    pub receiver: Option<Type<'db>>,
}
