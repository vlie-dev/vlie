// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How the parameters of two members compare in one class that has both, by
//! the types its supertypes give them (JLS 8.4.2, 4.8).

use vlie_item_tree::TypeRef;
use vlie_type_model::TypeArg;

use super::functions::{Function, Shape};
use super::relation::{matching_methods, member_name};
use super::*;

pub(super) mod changed;
mod same;
pub(super) use same::both;
use same::{bound_of, same_erasure, same_type, variance, written_matches};

/// The class whose value the Kotlin compiler passes a `suspend` function last.
const CONTINUATION: &str = "Lkotlin/coroutines/Continuation;";

/// How a member relates to one above it that has its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Match {
    /// It overrides the one above.
    Overrides,
    /// It doesn't, and a class can't have both, because their declared types
    /// have one erasure (JLS 8.4.8.3).
    Clashes,
    /// It is another overload.
    Overloads,
    /// A type that decides it doesn't resolve. Each caller chooses what that
    /// means to it.
    Unknown,
}

/// A type variable, by its declaration.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Variable<'db> {
    /// The variable of the compared member itself at a position.
    Own(usize),
    /// That of a class, or of a method around one, at a position.
    Of(TypeId<'db>, u16),
}

/// What a type erases to.
#[derive(Clone)]
enum Erasure {
    /// A JVM descriptor.
    Known(String),
    /// Nothing resolves the name, which compares as it is written.
    Written(TypeRef),
    /// It depends on a type that doesn't resolve and isn't written there.
    Unknown,
}

/// A parameter type as a member of the class that reads it.
struct Parameter<'db> {
    erasure: Erasure,
    /// The type variable that the type is, or that it is an array of.
    variable: Option<Variable<'db>>,
    /// Whether the supertype gives it, as the argument of a type variable.
    argument: bool,
}

/// The type of a parameter as its declaration states it.
#[derive(Clone, Copy)]
pub(super) enum Stated<'a, 'db> {
    Written(&'a TypeRef),
    /// The type of the initializer of a property that has no written one.
    Inferred(Type<'db>),
}

/// What a resolved type erases to, beneath `dimensions` of arrays.
struct Erased<'db> {
    element: Option<String>,
    dimensions: usize,
    /// The type variable that the element is.
    variable: Option<Variable<'db>>,
}

impl Erased<'_> {
    fn erasure(self) -> Erasure {
        self.element.map_or(Erasure::Unknown, |element| {
            Erasure::Known("[".repeat(self.dimensions) + &element)
        })
    }
}

struct Signature<'db> {
    parameters: Vec<Parameter<'db>>,
    /// How many type variables the member itself has.
    variables: usize,
}

/// How the class that reads a member reaches the class that declares it.
#[derive(Clone, Copy)]
enum Reach<'db> {
    /// It is that class.
    Itself,
    /// By this supertype, with its arguments.
    Through(Type<'db>),
    /// By a raw type, whose members have erased types (JLS 4.8).
    Raw,
    /// No supertype that resolves leads there.
    Unknown,
}

/// A member with the names of its own type variables.
struct Member<'db> {
    id: MemberId<'db>,
    variables: Vec<String>,
}

/// A member with the parameter types that are compared.
type Compared<'a, 'db> = (&'a Member<'db>, &'a [Stated<'a, 'db>]);

/// Compares members as a class reads them that declares or inherits both.
pub(super) struct ClassReader<'db> {
    pub(super) db: &'db dyn Db,
    pub(super) view: vlie_declaration_index::ClassViewKey<'db>,
    class: TypeId<'db>,
    /// Whether the class is a Kotlin one, which overrides by the rules of
    /// Kotlin.
    kotlin: bool,
}

impl<'db> ClassReader<'db> {
    pub(super) fn new(
        db: &'db dyn Db,
        view: vlie_declaration_index::ClassViewKey<'db>,
        class: TypeId<'db>,
    ) -> Self {
        let kotlin = crate::spelling::declared_in_kotlin(db, class);
        Self {
            db,
            view,
            class,
            kotlin,
        }
    }

    /// How the method `sub` relates to the method `sup`, by their parameters.
    ///
    /// `sub` overrides `sup` when it has the same parameter types and as many
    /// type variables, or in Java when its types are the erasures of those of
    /// `sup` (JLS 8.4.2). A type variable of the class of `sup` stands for the
    /// argument the reading class gives it, and through a raw type for its
    /// erasure.
    pub(super) fn methods(&self, sub: MemberId<'db>, sup: MemberId<'db>) -> Match {
        let mine = Function::of(self.db, self.view, sub);
        let theirs = Function::of(self.db, self.view, sup);
        self.functions((sub, &mine), (sup, &theirs))
    }

    /// How two methods relate by the parameters given with each.
    fn functions(
        &self,
        (sub, mine): (MemberId<'db>, &Function),
        (sup, theirs): (MemberId<'db>, &Function),
    ) -> Match {
        let (sub, sup) = (self.method(sub), self.method(sup));
        let jvm = (mine.jvm(), theirs.jvm());
        let jvm = (stated(&jvm.0), stated(&jvm.1));
        let (left, right) = ((&sub, &jvm.0[..]), (&sup, &jvm.1[..]));
        if self.kotlin {
            self.as_kotlin((&sub, mine), (&sup, theirs))
                .unwrap_or_else(|| self.clash(left, right))
        } else {
            self.relate(left, right, false)
        }
    }

    /// How two methods relate as Kotlin declares them; `None` when neither
    /// overrides the other.
    fn as_kotlin(
        &self,
        (sub, mine): (&Member<'db>, &Function),
        (sup, theirs): (&Member<'db>, &Function),
    ) -> Option<Match> {
        let (mut left, mut right) = (stated(&mine.declared), stated(&theirs.declared));
        // Kotlin reads a Java method that takes a continuation last as a
        // `suspend` function.
        let resumes = |suspend: bool, java: &mut Vec<_>, member| {
            let resumes = suspend
                && java
                    .last()
                    .is_some_and(|&last| self.is_continuation(member, last));
            if resumes {
                java.pop();
            }
            resumes
        };
        let (mine_suspends, theirs_suspends) = match (mine.kotlin, theirs.kotlin) {
            (true, false) => (mine.suspend, resumes(mine.suspend, &mut right, sup)),
            (false, true) => (resumes(theirs.suspend, &mut left, sub), theirs.suspend),
            _ => (mine.suspend, theirs.suspend),
        };
        if left.len() != right.len() || self.shape(sub.id, mine) != self.shape(sup.id, theirs) {
            return None;
        }
        // Kotlin reads a Java box as a primitive that may be null, which
        // either form of the primitive overrides.
        let found = self.verdict((sub, &left), (sup, &right), !theirs.kotlin)?;
        // One of two such functions has to override the other, which the
        // language refuses.
        Some(if mine_suspends == theirs_suspends {
            found
        } else {
            Match::Clashes
        })
    }

    fn is_continuation(&self, member: &Member<'db>, ty: Stated<'_, 'db>) -> bool {
        let read = self.parameter(member, self.reach(member.id), ty);
        match read.erasure {
            Erasure::Known(erased) => erased == CONTINUATION,
            Erasure::Written(written) => written_matches(&written, CONTINUATION),
            Erasure::Unknown => false,
        }
    }

    /// The shape in which Kotlin reads the method `id`. A Java method has that
    /// of the Kotlin function it overrides.
    fn shape(&self, id: MemberId<'db>, function: &Function) -> Shape {
        let (db, view) = (self.db, self.view);
        if function.kotlin || function.declared.is_empty() {
            return function.shape;
        }
        let Some(name) = member_name(db, view, id) else {
            return function.shape;
        };
        let reader = ClassReader::new(db, view, id.owner);
        all_supertypes(db, view, id.owner)
            .into_iter()
            .filter(|&class| crate::spelling::declared_in_kotlin(db, class))
            .flat_map(|class| matching_methods(db, view, class, &name))
            .find(|&above| reader.methods(id, above) == Match::Overrides)
            .map_or(function.shape, |above| Function::of(db, view, above).shape)
    }

    /// How the Java method `method`, which takes the parameters `params`,
    /// relates to an accessor of the Kotlin property `property` that takes
    /// `types`.
    pub(super) fn accessor(
        &self,
        (method, params): (MemberId<'db>, &[TypeRef]),
        (property, types): (MemberId<'db>, &[Stated<'_, 'db>]),
    ) -> Match {
        let (method, property) = (self.method(method), self.property(property));
        let params = stated(params);
        self.relate((&method, &params), (&property, types), false)
    }

    /// Whether the receivers `left` and `right` of two Kotlin properties, each
    /// with its property, are one type, their type arguments included. `None`
    /// when a type that decides it doesn't resolve.
    pub(super) fn same_receiver(
        &self,
        left: (MemberId<'db>, &TypeRef),
        right: (MemberId<'db>, &TypeRef),
    ) -> Option<bool> {
        let reaches = (self.reach(left.0), self.reach(right.0));
        let members = (self.property(left.0), self.property(right.0));
        let mut same = Some(true);
        let mut pairs = vec![(left.1, right.1)];
        while let Some((left, right)) = pairs.pop() {
            let l = self.parameter(&members.0, reaches.0, Stated::Written(left));
            let r = self.parameter(&members.1, reaches.1, Stated::Written(right));
            same = both(same, same_type(&l, &r, false));
            // A variable's argument isn't written with its own arguments.
            if let (
                TypeRef::Named {
                    type_args: a,
                    nullable: an,
                    ..
                },
                TypeRef::Named {
                    type_args: b,
                    nullable: bn,
                    ..
                },
            ) = (left.unannotated(), right.unannotated())
                && !(self.is_variable(&members.0, left) || self.is_variable(&members.1, right))
            {
                let variances = || a.iter().map(variance).eq(b.iter().map(variance));
                same = both(same, Some(an == bn && variances()));
                pairs.extend(a.iter().map(bound_of).zip(b.iter().map(bound_of)));
            }
        }
        same
    }

    fn is_variable(&self, member: &Member<'db>, ty: &TypeRef) -> bool {
        self.declared_variable(member, ty.unannotated()).is_some()
    }

    fn method(&self, id: MemberId<'db>) -> Member<'db> {
        let variables =
            vlie_inference_bodies::method_type_param_names(self.db, self.view, id.owner, id.index)
                .unwrap_or_default();
        Member { id, variables }
    }

    fn property(&self, id: MemberId<'db>) -> Member<'db> {
        Member {
            id,
            variables: properties::own_variables(self.db, id),
        }
    }

    /// How `sub` relates to `sup` by the types given with each. With `boxes`
    /// a primitive also overrides its box.
    fn relate(&self, sub: Compared<'_, 'db>, sup: Compared<'_, 'db>, boxes: bool) -> Match {
        self.verdict(sub, sup, boxes)
            .unwrap_or_else(|| self.clash(sub, sup))
    }

    /// How two members relate that aren't one method. The JVM tells them apart
    /// by the erasures of their declared types.
    fn clash(&self, (sub, mine): Compared<'_, 'db>, (sup, theirs): Compared<'_, 'db>) -> Match {
        if mine.len() != theirs.len() {
            return Match::Overloads;
        }
        let mine = self.signature(sub, mine, Reach::Raw);
        let theirs = self.signature(sup, theirs, Reach::Raw);
        let one = mine
            .parameters
            .iter()
            .zip(&theirs.parameters)
            .map(|(l, r)| same_erasure(l, r, false))
            .fold(Some(true), both);
        if one == Some(false) {
            Match::Overloads
        } else {
            Match::Clashes
        }
    }

    /// Whether `sub` overrides `sup`, or that isn't known; `None` when it
    /// doesn't.
    fn verdict(
        &self,
        (sub, mine): Compared<'_, 'db>,
        (sup, theirs): Compared<'_, 'db>,
        boxes: bool,
    ) -> Option<Match> {
        if mine.len() != theirs.len() {
            return None;
        }
        let mine = self.signature(sub, mine, self.reach(sub.id));
        let theirs = self.signature(sup, theirs, self.reach(sup.id));
        let pairs = || mine.parameters.iter().zip(&theirs.parameters);
        let same = pairs()
            .map(|(l, r)| same_type(l, r, boxes))
            .fold(Some(mine.variables == theirs.variables), both);
        let erased = pairs()
            .map(|(l, r)| both(Some(l.variable.is_none()), same_erasure(l, r, boxes)))
            .fold(Some(!self.kotlin && mine.variables == 0), both);
        match (same, erased) {
            (Some(true), _) | (_, Some(true)) => Some(Match::Overrides),
            (Some(false), Some(false)) => None,
            _ => Some(Match::Unknown),
        }
    }

    fn reach(&self, member: MemberId<'db>) -> Reach<'db> {
        let Self {
            db, view, class, ..
        } = *self;
        if member.owner == class {
            return Reach::Itself;
        }
        // Java reads every supertype of a raw type as a raw one too.
        let above = if self.kotlin { view } else { view.jvm() };
        let declared = crate::type_text::declared_type(db, view, class);
        vlie_inference_bodies::parameterized_supertypes(db, above, declared)
            .iter()
            .copied()
            .find(
                |ty| matches!(ty.kind(db), TypeKind::Applied { base, .. } if *base == member.owner),
            )
            .map_or(Reach::Unknown, |ty| {
                if vlie_inference_bodies::is_raw_class_type(db, view, ty) {
                    Reach::Raw
                } else {
                    Reach::Through(ty)
                }
            })
    }

    fn signature(
        &self,
        member: &Member<'db>,
        types: &[Stated<'_, 'db>],
        reach: Reach<'db>,
    ) -> Signature<'db> {
        Signature {
            parameters: types
                .iter()
                .map(|&ty| self.parameter(member, reach, ty))
                .collect(),
            variables: match reach {
                Reach::Raw => 0,
                _ => member.variables.len(),
            },
        }
    }

    fn parameter(
        &self,
        member: &Member<'db>,
        reach: Reach<'db>,
        stated: Stated<'_, 'db>,
    ) -> Parameter<'db> {
        let (db, owner) = (self.db, member.id.owner);
        let ty = match stated {
            Stated::Written(ty) => ty,
            Stated::Inferred(ty) => return self.given(reach, owner, ty, false),
        };
        let (element, dimensions, boxed) = array_element_in(db, owner, ty);
        let fixed = |erasure| Parameter {
            erasure,
            variable: None,
            argument: false,
        };
        if matches!(element, TypeRef::Error) {
            return fixed(Erasure::Unknown);
        }
        let variable = self.declared_variable(member, &element);
        if variable.is_none()
            && let Some(erased) = open_parameter_erasure(db, owner, ty)
        {
            return fixed(Erasure::Known(erased));
        }
        let read = match variable {
            Some(variable) => self.variable(member, reach, variable, boxed),
            // A body's class sees types and variables that no import names.
            None => match self
                .resolved_in_body(member.id, &element)
                .or_else(|| self.builtin(owner, &element))
            {
                Some(ty) => self.given(reach, owner, ty, boxed),
                None => return fixed(Erasure::Written(ty.clone())),
            },
        };
        Parameter {
            erasure: match read.erasure {
                Erasure::Known(erased) => Erasure::Known("[".repeat(dimensions) + &erased),
                other => other,
            },
            ..read
        }
    }

    /// The type variable that `ty` names in the scope of `member`: one of its
    /// own, or of the classes around it that it sees.
    fn declared_variable(&self, member: &Member<'db>, ty: &TypeRef) -> Option<Variable<'db>> {
        let name = match ty {
            TypeRef::Named {
                qualifier,
                name,
                type_args,
                ..
            } if qualifier.is_empty() && type_args.is_empty() => name,
            TypeRef::TypeVariable { name, .. } => name,
            _ => return None,
        };
        if let Some(position) = member.variables.iter().position(|v| v == name.as_str()) {
            return Some(Variable::Own(position));
        }
        let mut scope = Some(member.id.owner);
        while let Some(class) = scope {
            let declared = vlie_hir_queries::class_type_params(self.db, self.view, class);
            if let Some(position) = declared.iter().position(|p| p.name == *name) {
                return Some(Variable::Of(class, u16::try_from(position).ok()?));
            }
            if vlie_hir_queries::is_local_or_anonymous(self.db, class) {
                return None;
            }
            scope = vlie_declaration_index::enclosing_instance_class_in(self.db, self.view, class);
        }
        None
    }

    /// The type `ty` names in the body that declares the class of `member`.
    fn resolved_in_body(&self, member: MemberId<'db>, ty: &TypeRef) -> Option<Type<'db>> {
        let db = self.db;
        let (DeclOrigin::Source(file)
        | DeclOrigin::Local { file, .. }
        | DeclOrigin::Anonymous { file, .. }) = member.owner.origin(db)
        else {
            return None;
        };
        let imports = vlie_name_resolution::file_import_map(db, db.lookup_file(file)?);
        vlie_inference_bodies::resolve_member_type_ref(db, &imports, member.owner, member.index, ty)
    }

    /// The Kotlin builtin type that `ty` names in the library class `owner`:
    /// one that no archive has to declare, such as the `kotlin.Any` that
    /// `equals` takes.
    fn builtin(&self, owner: TypeId<'db>, ty: &TypeRef) -> Option<Type<'db>> {
        let db = self.db;
        let TypeRef::Named {
            qualifier,
            name,
            nullable,
            ..
        } = ty
        else {
            return None;
        };
        if !matches!(owner.origin(db), DeclOrigin::Bytecode | DeclOrigin::Error) {
            return None;
        }
        let base =
            vlie_declaration_index::kotlin_builtin_type_id_in_view(db, self.view, name.as_str())?;
        let package = base.fqn(db).package;
        let named = qualifier.iter().map(|segment| segment.as_str());
        named.eq(package.split('.')).then(|| {
            let kind = TypeKind::Applied {
                base,
                args: Box::default(),
                outer: None,
            };
            Type::new(db, kind, *nullable)
        })
    }

    /// What `variable`, which a parameter of `member` names, stands for.
    fn variable(
        &self,
        member: &Member<'db>,
        reach: Reach<'db>,
        variable: Variable<'db>,
        boxed: bool,
    ) -> Parameter<'db> {
        match variable {
            Variable::Of(class, position) => {
                let ty = TypeKind::TypeParam {
                    owner: class,
                    index: position,
                };
                let ty = Type::new(self.db, ty, vlie_type_model::Nullability::NotNull);
                self.given(reach, member.id.owner, ty, boxed)
            }
            Variable::Own(position) => Parameter {
                erasure: self.own_bound(member, reach, position),
                variable: (!matches!(reach, Reach::Raw)).then_some(variable),
                argument: false,
            },
        }
    }

    /// The erasure of the type variable of `member` at `position`. Its bound
    /// can be a variable of the class, which has the argument of that one.
    fn own_bound(&self, member: &Member<'db>, reach: Reach<'db>, position: usize) -> Erasure {
        let (db, view, id) = (self.db, self.view, member.id);
        let written = TypeRef::TypeVariable {
            name: vlie_item_tree::Name::new(member.variables[position].as_str()),
            nullable: vlie_type_model::Nullability::NotNull,
        };
        if let Some(erased) = own_variable_erasure(db, view, id, &written) {
            return Erasure::Known(erased);
        }
        let bound = vlie_hir_queries::method_type_param_owner_in_view(db, view, id.owner, id.index)
            .zip(u16::try_from(position).ok())
            .and_then(|(own, position)| {
                let mut seen = FxHashSet::default();
                let mut position = position;
                loop {
                    let bounds =
                        vlie_inference_bodies::type_parameter_upper_bounds(db, view, own, position);
                    let bound = bounds.first().copied()?;
                    match bound.kind(db) {
                        TypeKind::TypeParam { owner, index } if *owner == own => {
                            position = *index;
                            if !seen.insert(position) {
                                return None;
                            }
                        }
                        _ => return Some(bound),
                    }
                }
            });
        match bound {
            Some(bound) => self.given(reach, id.owner, bound, true).erasure,
            None => Erasure::Unknown,
        }
    }

    /// `ty`, which a member of `owner` names, as the class reads it.
    fn given(
        &self,
        reach: Reach<'db>,
        owner: TypeId<'db>,
        ty: Type<'db>,
        boxed: bool,
    ) -> Parameter<'db> {
        let read = self.erased(ty, boxed);
        let (dimensions, variable) = (read.dimensions, read.variable);
        let kept = Parameter {
            erasure: read.erasure(),
            variable,
            argument: false,
        };
        let Some(Variable::Of(scope, position)) = variable else {
            return kept;
        };
        let argument = match reach {
            Reach::Itself => return kept,
            Reach::Raw => {
                return Parameter {
                    variable: None,
                    ..kept
                };
            }
            Reach::Unknown => Argument::Unknown,
            Reach::Through(supertype) => self.argument(supertype, owner, scope, position),
        };
        match argument {
            Argument::None => kept,
            Argument::Unknown => Parameter {
                erasure: Erasure::Unknown,
                variable: None,
                argument: true,
            },
            Argument::Type(argument) => {
                // Java writes a type argument as a class.
                let mut read = self.erased(argument, boxed || !self.kotlin);
                read.dimensions += dimensions;
                Parameter {
                    variable: read.variable,
                    erasure: read.erasure(),
                    argument: true,
                }
            }
        }
    }

    /// The argument that `supertype`, an instance of `owner`, has for the
    /// variable of `scope` at `position`.
    fn argument(
        &self,
        supertype: Type<'db>,
        owner: TypeId<'db>,
        scope: TypeId<'db>,
        position: u16,
    ) -> Argument<'db> {
        let db = self.db;
        let mut instance = Some(supertype);
        let mut class = owner;
        while class != scope {
            instance = instance.and_then(|ty| match ty.kind(db) {
                TypeKind::Applied { outer, .. } => *outer,
                _ => None,
            });
            let Some(around) = vlie_inference_bodies::lexically_enclosing_class(db, class) else {
                // It belongs to a method around the class.
                return Argument::None;
            };
            class = around;
        }
        match instance.map(|ty| ty.kind(db)) {
            Some(TypeKind::Applied { args, .. }) => match args.get(usize::from(position)) {
                // A supertype takes no wildcard argument (JLS 8.1.4).
                Some(TypeArg::Invariant(argument)) => Argument::Type(*argument),
                _ => Argument::Unknown,
            },
            _ if self.is_within(scope) => Argument::None,
            _ => Argument::Unknown,
        }
    }

    /// Whether the reading class is declared within `scope`, whose type
    /// variables it then names itself.
    fn is_within(&self, scope: TypeId<'db>) -> bool {
        let around =
            |class: &TypeId<'db>| vlie_inference_bodies::lexically_enclosing_class(self.db, *class);
        std::iter::successors(Some(self.class), around).any(|class| class == scope)
    }

    /// The JVM descriptor `ty` erases to, a type variable to that of its
    /// leftmost bound (JLS 4.6).
    fn erased(&self, ty: Type<'db>, boxed: bool) -> Erased<'db> {
        let db = self.db;
        let (mut ty, mut boxed) = (ty, boxed);
        let mut dimensions = 0;
        let mut variable = None;
        let mut seen = FxHashSet::default();
        let element = loop {
            match ty.kind(db) {
                TypeKind::TypeParam { owner, index } => {
                    variable.get_or_insert(Variable::Of(*owner, *index));
                    let bounds = vlie_inference_bodies::type_parameter_upper_bounds(
                        db, self.view, *owner, *index,
                    );
                    match bounds.first() {
                        Some(&bound) if seen.insert(ty) => (ty, boxed) = (bound, true),
                        _ => break Some("Ljava/lang/Object;".to_owned()),
                    }
                }
                TypeKind::Intersection(parts) => match parts.first() {
                    Some(&first) => ty = first,
                    None => break None,
                },
                TypeKind::Array(element) if variable.is_none() => {
                    dimensions += 1;
                    (ty, boxed) = (*element, false);
                }
                TypeKind::Applied { base, args, .. }
                    if variable.is_none()
                        && base.fqn(db).package == "kotlin"
                        && base.fqn(db).class_path.as_ref() == ["Array"]
                        && let Some(TypeArg::Invariant(element) | TypeArg::Covariant(element)) =
                            args.first() =>
                {
                    dimensions += 1;
                    (ty, boxed) = (*element, true);
                }
                TypeKind::Flexible { lower, .. } => ty = *lower,
                _ => break type_descriptor(db, ty, boxed),
            }
        };
        Erased {
            element,
            dimensions,
            variable,
        }
    }
}

fn stated<'a, 'db>(types: &'a [TypeRef]) -> Vec<Stated<'a, 'db>> {
    types.iter().map(Stated::Written).collect()
}

/// What a supertype has for a type variable of its class.
enum Argument<'db> {
    /// None: the variable is one that the reading class sees too.
    None,
    Type(Type<'db>),
    Unknown,
}
