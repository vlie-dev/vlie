// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which declarations of the name of an intrinsic take a call of it. Kotlin
//! gives the call to the nearest declaration that is applicable, so one that
//! isn't leaves it to the intrinsic.

use crate::constant::{WrittenContextType, written_type_subtype};
use vlie_binary_declarations::KotlinValueParam;
use vlie_hir_queries::{
    BindingId, BodyWithSourceMap, Expr, ExprId, ImplicitReceiverKind, Pat, Stmt,
};
use vlie_item_tree::{
    CONSTRUCTOR_NAME, ConstructorItem, FunctionItem, Item, MemberItem, Modifiers, Name, ParamItem,
    PropertyItem, TypeParam, TypeRef, Visibility, queries::item_tree,
};
use vlie_salsa::{DeclOrigin, SourceFile, TypeId};
use vlie_type_model::Nullability;
use vlie_type_model::constant::Constant;

use super::{Evaluator, KotlinConstType, builtin_const_type, non_null_type_ref};
use crate::import_map::{FileImportMap, file_import_map};
use crate::types::ResolvedName;

/// A call of an intrinsic whose operands have been evaluated.
pub(super) struct IntrinsicCall<'v, 'db> {
    pub(super) at: ExprId<'db>,
    /// The value an extension is called on.
    pub(super) receiver: Option<&'v Constant>,
    pub(super) argument: Option<(ExprId<'db>, &'v Constant)>,
}

/// What a declaration says of the calls it takes.
struct Signature<'t> {
    receiver: Option<&'t TypeRef>,
    /// Whether it asks the calling scope for context values.
    context: Vec<&'t TypeRef>,
    operator: bool,
    callable: Callable<'t>,
    /// The name and the bounds of each type parameter.
    type_params: Vec<(&'t Name, &'t [TypeRef])>,
}

enum Callable<'t> {
    Function(Vec<Parameter<'t>>),
    /// A property, with its written type, whose value may be called.
    Property {
        is_const: bool,
        ty: Option<&'t TypeRef>,
    },
}

struct Parameter<'t> {
    ty: &'t TypeRef,
    shape: KotlinValueParam,
}

/// Where the types of a signature are written.
struct Written<'a, 'db> {
    imports: &'a FileImportMap<'db>,
    class: Option<TypeId<'db>>,
}

type Judge<'j, 'db> = dyn Fn(&Signature<'_>, &Written<'_, 'db>) -> bool + 'j;

impl<'t> Signature<'t> {
    fn written(
        receiver: Option<&'t TypeRef>,
        params: &'t [ParamItem],
        type_params: &'t [TypeParam],
    ) -> Self {
        Self {
            receiver,
            context: Vec::new(),
            operator: false,
            callable: Callable::Function(
                params
                    .iter()
                    .map(|item| Parameter {
                        ty: &item.type_ref,
                        shape: KotlinValueParam {
                            name: item.name.as_str().into(),
                            has_default: item.has_default(),
                            is_vararg: item.modifiers.contains(Modifiers::VARARG),
                        },
                    })
                    .collect(),
            ),
            type_params: type_params
                .iter()
                .map(|param| (&param.name, &*param.bounds))
                .collect(),
        }
    }

    fn of_function(item: &'t FunctionItem) -> Self {
        Self {
            context: item
                .context_params
                .iter()
                .map(|param| &param.type_ref)
                .collect(),
            operator: item.modifiers.contains(Modifiers::OPERATOR),
            ..Self::written(item.receiver_type.as_ref(), &item.params, &item.type_params)
        }
    }

    fn of_property(item: &'t PropertyItem) -> Self {
        Self {
            context: item
                .context_params
                .iter()
                .map(|param| &param.type_ref)
                .collect(),
            callable: Callable::Property {
                is_const: item.modifiers.contains(Modifiers::CONST),
                ty: item.type_ref.as_ref(),
            },
            ..Self::written(item.receiver_type.as_ref(), &[], &item.type_params)
        }
    }

    fn of_constructor(item: &'t ConstructorItem) -> Self {
        Self::written(None, &item.params, &item.type_params)
    }
}

impl<'a, 'db> Evaluator<'a, 'db> {
    /// Whether `candidate` takes `call`. One whose parameters can't be read
    /// does, so that no value is given to a call of it.
    pub(super) fn takes_call(
        &self,
        candidate: &ResolvedName<'db>,
        call: &IntrinsicCall<'_, 'db>,
    ) -> bool {
        // A constructor or an `invoke` of a class takes the call, which is
        // for `takes_construction` to say.
        !matches!(candidate, ResolvedName::Type(_))
            && self
                .judge(candidate, &|signature, written| {
                    self.fits(signature, written, call)
                })
                .unwrap_or(true)
    }

    /// Whether `candidate` is an extension of `class` or of a class it
    /// inherits from.
    pub(super) fn extends_class(&self, candidate: &ResolvedName<'db>, class: TypeId<'db>) -> bool {
        self.judge(candidate, &|signature, written| {
            signature.receiver.is_some_and(|ty| {
                self.every_bound(signature, written, ty, &|bound| {
                    self.is_subclass(class, bound)
                })
            })
        })
        .unwrap_or(false)
    }

    /// What `judge` says of the signature of `candidate`, or `None` for a
    /// declaration whose signature can't be read.
    fn judge(&self, candidate: &ResolvedName<'db>, judge: &Judge<'_, 'db>) -> Option<bool> {
        let (owner, member_index) = match *candidate {
            ResolvedName::TopLevelFn { file, item_index }
            | ResolvedName::ScriptProperty { file, item_index } => {
                return self.judge_item(self.db.lookup_file(file)?, item_index, judge);
            }
            ResolvedName::Local(binding) => {
                return self.judge_local(self.func, self.bwsm, binding, judge);
            }
            ResolvedName::Captured { owner, binding } => {
                let body = vlie_hir_queries::function_body(self.db, owner);
                return self.judge_local(owner, &body, binding, judge);
            }
            ResolvedName::Member {
                owner,
                member_index,
            }
            | ResolvedName::Extension {
                receiver: owner,
                member_index,
            } => (owner, member_index),
            _ => return None,
        };
        match owner.origin(self.db) {
            DeclOrigin::Source(file) => {
                self.judge_source_member(self.db.lookup_file(file)?, owner, member_index, judge)
            }
            DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. } => None,
            _ => self.judge_binary_member(owner, member_index, judge),
        }
    }

    /// Reads the signature of a lexical Kotlin function from its HIR.
    fn judge_local(
        &self,
        func: vlie_hir_queries::FunctionLoc<'db>,
        body: &BodyWithSourceMap<'db>,
        binding: BindingId<'db>,
        judge: &Judge<'_, 'db>,
    ) -> Option<bool> {
        if !body.scopes.is_local_function(binding) {
            return None;
        }
        let literal = body.body.stmts.iter().find_map(|(_, stmt)| match stmt {
            Stmt::Let { pat, initializer: Some(value), .. }
                if matches!(&body.body.pats[*pat], Pat::Bind { binding: bound, .. } if *bound == binding) => Some(*value),
            _ => None,
        })?;
        let Expr::Lambda {
            params,
            param_types,
            signature,
            ..
        } = &body.body.exprs[literal]
        else {
            return None;
        };
        let parameters = params
            .iter()
            .zip(param_types.iter())
            .map(|(&pat, ty)| {
                let Pat::Bind { binding, .. } = &body.body.pats[pat] else {
                    return None;
                };
                Some(Parameter {
                    ty: ty.as_ref()?,
                    shape: KotlinValueParam {
                        name: body.body.bindings[*binding].name.clone(),
                        has_default: signature
                            .as_ref()
                            .is_some_and(|sig| sig.param_defaults.iter().any(|(p, _)| *p == pat)),
                        is_vararg: signature
                            .as_ref()
                            .is_some_and(|sig| sig.vararg == Some(pat)),
                    },
                })
            })
            .collect::<Option<Vec<_>>>()?;
        let type_params = signature
            .as_ref()
            .into_iter()
            .flat_map(|sig| sig.type_params.iter())
            .map(|param| (&param.name, &*param.bounds))
            .collect();
        let signature = Signature {
            receiver: signature
                .as_ref()
                .and_then(|sig| sig.receiver_type.as_ref()),
            context: signature
                .as_ref()
                .into_iter()
                .flat_map(|sig| sig.context_params.iter())
                .map(|(_, ty)| ty)
                .collect(),
            operator: signature.as_ref().is_some_and(|sig| sig.is_operator),
            callable: Callable::Function(parameters),
            type_params,
        };
        let written = Written {
            imports: self.fim,
            class: crate::enclosing_type_ids(self.db, func).first().copied(),
        };
        Some(judge(&signature, &written))
    }

    fn judge_item(
        &self,
        source: SourceFile,
        item_index: u32,
        judge: &Judge<'_, 'db>,
    ) -> Option<bool> {
        let signature = match item_tree(self.db, source).items.get(item_index as usize)? {
            Item::Function(item) => Signature::of_function(item),
            Item::Property(item) => Signature::of_property(item),
            _ => return None,
        };
        let imports = file_import_map(self.db, source);
        Some(judge(
            &signature,
            &Written {
                imports: &imports,
                class: None,
            },
        ))
    }

    fn judge_source_member(
        &self,
        source: SourceFile,
        owner: TypeId<'db>,
        member_index: u32,
        judge: &Judge<'_, 'db>,
    ) -> Option<bool> {
        let tree = item_tree(self.db, source);
        let Some(class) = vlie_declaration_index::class_item_for_fqn(tree, &owner.fqn(self.db))
        else {
            // A file's facade has the file's own declarations for members.
            return self.judge_item(source, member_index, judge);
        };
        let mut signature = match class.members.get(member_index as usize)? {
            MemberItem::Method(item) => Signature {
                operator: crate::resolve::member_shape::member_is_operator(
                    self.db,
                    self.fim.file,
                    owner,
                    member_index,
                ),
                ..Signature::of_function(item)
            },
            MemberItem::Property(item) => Signature::of_property(item),
            MemberItem::Constructor(item) => Signature::of_constructor(item),
            _ => return None,
        };
        if source.language(self.db) == vlie_salsa::Language::Java
            && let Callable::Function(params) = &mut signature.callable
        {
            for param in params {
                param.shape.name = Default::default();
                if param.shape.is_vararg
                    && let TypeRef::Array { element, .. } = param.ty
                {
                    param.ty = element;
                }
            }
        }
        let imports = file_import_map(self.db, source);
        Some(judge(
            &signature,
            &Written {
                imports: &imports,
                class: Some(owner),
            },
        ))
    }

    /// Reads the Kotlin signature a library states, which a Java one has
    /// none of.
    fn judge_binary_member(
        &self,
        owner: TypeId<'db>,
        member_index: u32,
        judge: &Judge<'_, 'db>,
    ) -> Option<bool> {
        let decl = vlie_declaration_index::type_decl_from(self.db, self.fim.file, owner);
        let receiver = decl.kotlin_receiver_type(member_index);
        let member = decl.member(self.db, member_index)?;
        let types = decl.kotlin_value_parameters(member_index);
        let value = decl.kotlin_return_type(member_index);
        let java_types;
        let callable = match &types {
            Some(types) => {
                let params = decl.member_kotlin_value_params(self.db, member_index)?;
                let params = types.iter().zip(&params).map(|(ty, param)| Parameter {
                    ty: match ty {
                        TypeRef::Array { element, .. } if param.is_vararg => element,
                        ty => ty,
                    },
                    shape: param.clone(),
                });
                Callable::Function(params.collect())
            }
            None if matches!(
                member.kind,
                vlie_declaration_types::MemberDeclKind::Method { .. }
                    | vlie_declaration_types::MemberDeclKind::Constructor { .. }
            ) =>
            {
                // Java class files have descriptor parameter types, and
                // ACC_VARARGS is represented on the member's modifiers.
                // Kotlin metadata alone supplies ParamDecl summaries.
                java_types = decl.member_param_type_refs(self.db, member_index);
                let last = java_types.len().checked_sub(1);
                Callable::Function(
                    java_types
                        .iter()
                        .enumerate()
                        .map(|(index, ty)| {
                            let is_vararg =
                                Some(index) == last && member.modifiers.contains(Modifiers::VARARG);
                            Parameter {
                                ty: match ty {
                                    TypeRef::Array { element, .. } if is_vararg => element,
                                    ty => ty,
                                },
                                shape: KotlinValueParam {
                                    name: Default::default(),
                                    has_default: false,
                                    is_vararg,
                                },
                            }
                        })
                        .collect(),
                )
            }
            // A property, which always states its type here.
            None => Callable::Property {
                is_const: false,
                ty: Some(value.as_ref()?),
            },
        };
        let type_params = decl
            .kotlin_type_parameters(member_index)
            .or_else(|| {
                decl.member_generic_signature(self.db, member_index)
                    .map(|params| params.to_vec())
            })
            .unwrap_or_default();
        let context = decl.kotlin_context_parameter_types(member_index);
        let signature = Signature {
            receiver: receiver.as_ref(),
            context: context.iter().collect(),
            operator: crate::resolve::member_shape::member_is_operator(
                self.db,
                self.fim.file,
                owner,
                member_index,
            ),
            callable,
            type_params: type_params
                .iter()
                .map(|param| (&param.name, &*param.bounds))
                .collect(),
        };
        Some(judge(
            &signature,
            &Written {
                imports: self.fim,
                class: Some(owner),
            },
        ))
    }

    /// Whether a constructor of the class `tid` takes `call`, or an `invoke`
    /// of its companion object, or of `tid` where that is an object.
    pub(super) fn takes_construction(
        &self,
        tid: TypeId<'db>,
        call: &IntrinsicCall<'_, 'db>,
    ) -> bool {
        let file = self.fim.file;
        let view = vlie_declaration_index::ClassViewKey::of_file(self.db, file);
        let declaration = vlie_declaration_index::type_decl_in(self.db, view, tid);
        let object = matches!(
            declaration.kind(self.db),
            vlie_declaration_types::DeclKind::Object
                | vlie_declaration_types::DeclKind::CompanionObject
        );
        let value = vlie_declaration_index::companion_type_id_in(self.db, view, tid)
            .or_else(|| object.then_some(tid));
        if value.is_some_and(|value| self.has_invoke(call, Some(value), false)) {
            return true;
        }
        let is_inside = crate::enclosing_type_ids(self.db, self.func).contains(&tid);
        let source = match tid.origin(self.db) {
            DeclOrigin::Source(file) => self.db.lookup_file(file),
            _ => None,
        };
        let Some(source) = source else {
            return crate::members_over_type_closure(self.db, tid, CONSTRUCTOR_NAME, file)
                .iter()
                .any(|constructor| self.takes_call(constructor, call));
        };
        let tree = item_tree(self.db, source);
        let imports = file_import_map(self.db, source);
        let written = Written {
            imports: &imports,
            class: Some(tid),
        };
        vlie_declaration_index::class_item_for_fqn(tree, &tid.fqn(self.db)).is_none_or(|class| {
            class.members.iter().any(|member| match member {
                MemberItem::Constructor(item) => {
                    (is_inside || item.visibility != Visibility::Private)
                        && self.fits(&Signature::of_constructor(item), &written, call)
                }
                _ => false,
            })
        })
    }

    fn fits(
        &self,
        signature: &Signature<'_>,
        written: &Written<'_, 'db>,
        call: &IntrinsicCall<'_, 'db>,
    ) -> bool {
        if !self.contexts_fit(signature, written, call.at) {
            return false;
        }
        let takes_receiver =
            |ty: Option<&TypeRef>| self.takes_receiver(signature, written, ty, call);
        match &signature.callable {
            Callable::Function(params) => {
                takes_receiver(signature.receiver)
                    && self.takes_argument(signature, written, params, call)
            }
            Callable::Property { is_const, ty } => {
                let expanded = ty.and_then(|ty| self.expand_written_alias(signature, written, ty));
                let ty = expanded.as_ref().or(*ty);
                if let Some(TypeRef::Function {
                    receiver,
                    params,
                    nullable,
                    ..
                }) = ty.map(TypeRef::unannotated)
                {
                    let receiver = receiver.as_deref();
                    // The receiver of the function can also be its first
                    // argument.
                    let params: Vec<_> = receiver
                        .into_iter()
                        .chain(params.iter())
                        .map(|ty| Parameter {
                            ty,
                            shape: KotlinValueParam::default(),
                        })
                        .collect();
                    let as_value = takes_receiver(signature.receiver)
                        && self.takes_argument(signature, written, &params, call);
                    let as_extension = receiver.is_some()
                        && signature.receiver.is_none()
                        && takes_receiver(receiver)
                        && self.takes_argument(signature, written, &params[1..], call);
                    return *nullable != Nullability::Nullable && (as_value || as_extension);
                }
                // A `const val` has a built-in type, written or not.
                let class = ty.and_then(|ty| self.written_class(ty, written));
                let nullable = ty.is_some_and(|ty| {
                    matches!(
                        ty.unannotated(),
                        TypeRef::Named {
                            nullable: Nullability::Nullable,
                            ..
                        } | TypeRef::TypeVariable {
                            nullable: Nullability::Nullable,
                            ..
                        }
                    )
                });
                takes_receiver(signature.receiver)
                    && ((class.is_none() && !is_const) || self.has_invoke(call, class, nullable))
            }
        }
    }

    /// Whether the declared context parameters can be supplied by the
    /// lexical context parameters and implicit receivers at this use.
    fn contexts_fit(
        &self,
        signature: &Signature<'_>,
        written: &Written<'_, 'db>,
        at: ExprId<'db>,
    ) -> bool {
        if signature.context.is_empty() {
            return true;
        }
        if self.stored {
            return false;
        }
        let site = self.use_site(at);
        let receivers = crate::receivers::compute_static_receivers(self.db, self.fim, self.func);
        let enclosing = crate::enclosing_type_ids(self.db, self.func);
        let own = Written {
            imports: self.fim,
            class: enclosing.first().copied(),
        };
        let as_written = |type_ref| WrittenContextType::Written {
            type_ref,
            imports: own.imports,
            owner: own.class,
        };
        let extension_type = self
            .db
            .lookup_file(self.func.file(self.db))
            .and_then(|file| {
                let tree = item_tree(self.db, file);
                let declared = vlie_hir_queries::FunctionLoc::new(
                    self.db,
                    self.func.file(self.db),
                    self.func.item_loc(self.db).cloned(),
                    self.func.owner(self.db),
                    None,
                );
                declared
                    .property_item(self.db, tree)
                    .and_then(|p| p.receiver_type.as_ref())
                    .or_else(|| {
                        declared
                            .function_item(self.db, tree)
                            .and_then(|f| f.receiver_type.as_ref())
                    })
            });
        let mut available: Vec<_> = crate::receivers::receivers_in_force(
            self.db,
            self.fim.file,
            self.bwsm,
            site.scope,
            &receivers,
        )
        .filter_map(|receiver| match receiver.kind {
            ImplicitReceiverKind::Dispatch => Some(WrittenContextType::Dispatch(receiver.type_id)),
            ImplicitReceiverKind::Extension => extension_type.map(as_written),
        })
        .collect();
        let local_context = self
            .bwsm
            .body
            .exprs
            .iter()
            .filter_map(|(_, expr)| {
                let Expr::Lambda {
                    body,
                    signature: Some(signature),
                    ..
                } = expr
                else {
                    return None;
                };
                self.bwsm
                    .scopes
                    .encloses(self.bwsm.scopes.scope_of(*body), site.scope)
                    .then_some(signature.context_params.iter())
            })
            .flatten();
        available.extend(
            self.bwsm
                .body
                .context_params
                .iter()
                .chain(local_context)
                .map(|(_, ty)| as_written(ty)),
        );
        signature.context.iter().all(|required| {
            available
                .iter()
                .any(|&actual| self.context_type_fits(signature, written, required, actual))
        })
    }

    fn context_type_fits(
        &self,
        signature: &Signature<'_>,
        written: &Written<'_, 'db>,
        required: &TypeRef,
        actual: WrittenContextType<'_, 'db>,
    ) -> bool {
        let view = vlie_declaration_index::ClassViewKey::of_file(self.db, self.fim.file);
        // A callable's own parameter shadows a classifier of that name.
        // Follow its upper bounds, preserving a nullable use of the variable.
        let mut pending = vec![(required, false)];
        let mut visited = Vec::new();
        while let Some((bound, nullable)) = pending.pop() {
            if let TypeRef::Named {
                qualifier,
                name,
                nullable: written_nullability,
                ..
            } = bound.unannotated()
                && qualifier.is_empty()
                && let Some((_, bounds)) = signature
                    .type_params
                    .iter()
                    .find(|(parameter, _)| *parameter == name)
            {
                let nullable = nullable || *written_nullability == Nullability::Nullable;
                if !visited.contains(&(name, nullable)) {
                    visited.push((name, nullable));
                    pending.extend(bounds.iter().map(|bound| (bound, nullable)));
                }
                continue;
            }
            let adjusted = nullable.then(|| bound.clone().or_nullable(Nullability::Nullable));
            let bound = adjusted.as_ref().unwrap_or(bound);
            let target = WrittenContextType::Written {
                type_ref: bound,
                imports: written.imports,
                owner: written.class,
            };
            if let Some(result) = written_type_subtype(self.db, view, actual, target) {
                if !result {
                    return false;
                }
                continue;
            }
            // In a frontend-only consumer the relation provider may not be
            // linked. The declared-class relation can still decide a
            // non-parameterized type, keeping its outer nullability.
            let (class, nullable) = match actual {
                WrittenContextType::Dispatch(class) => (Some(class), false),
                WrittenContextType::Written {
                    type_ref,
                    imports,
                    owner,
                } => {
                    let actual_scope = Written {
                        imports,
                        class: owner,
                    };
                    let TypeRef::Named {
                        type_args,
                        nullable,
                        ..
                    } = type_ref.unannotated()
                    else {
                        return false;
                    };
                    if !type_args.is_empty() {
                        return false;
                    }
                    (
                        self.written_class(type_ref, &actual_scope),
                        *nullable == Nullability::Nullable,
                    )
                }
            };
            let TypeRef::Named { type_args, .. } = bound.unannotated() else {
                return false;
            };
            if !type_args.is_empty()
                || (nullable && !self.accepts_null(signature, written, bound))
                || !class
                    .zip(self.written_class(bound, written))
                    .is_some_and(|(class, target)| self.is_subclass(class, target))
            {
                return false;
            }
        }
        true
    }

    fn takes_receiver(
        &self,
        signature: &Signature<'_>,
        written: &Written<'_, 'db>,
        ty: Option<&TypeRef>,
        call: &IntrinsicCall<'_, 'db>,
    ) -> bool {
        match (ty, call.receiver) {
            (None, None) => true,
            (None, Some(_)) => false,
            (Some(ty), Some(value)) => self.accepts(signature, written, ty, None, value),
            // An implicit receiver can take the place of a written one.
            (Some(ty), None) => {
                !self.stored
                    || crate::enclosing_type_ids(self.db, self.func)
                        .iter()
                        .any(|&class| {
                            self.every_bound(signature, written, ty, &|bound| {
                                self.is_subclass(class, bound)
                            })
                        })
            }
        }
    }

    fn takes_argument(
        &self,
        signature: &Signature<'_>,
        written: &Written<'_, 'db>,
        params: &[Parameter<'_>],
        call: &IntrinsicCall<'_, 'db>,
    ) -> bool {
        let names = match &self.bwsm.body.exprs[call.at] {
            Expr::Call { arg_names, .. } => arg_names.as_ref(),
            _ => &[],
        };
        let shapes: Vec<_> = params.iter().map(|param| param.shape.clone()).collect();
        let Ok(mapping) = vlie_item_tree::map_kotlin_arguments(
            &shapes,
            usize::from(call.argument.is_some()),
            names,
            vlie_item_tree::LastArgument::InOrder,
        ) else {
            return false;
        };
        match call.argument {
            None => true,
            Some((expr, value)) => mapping.first().is_some_and(|mapped| {
                let param = &params[mapped.index()];
                // Named varargs and spreads supply the array itself. A
                // constant scalar can only supply a positional element.
                (!param.shape.is_vararg
                    || (!names.first().is_some_and(Option::is_some)
                        && !matches!(self.bwsm.body.exprs[expr], Expr::Spread(_))))
                    && self.accepts(signature, written, param.ty, Some(expr), value)
            }),
        }
    }

    /// Whether a value's class has an applicable operator for this call.
    /// The property receiver has already been checked; invoke takes the
    /// value returned by the property as its receiver.
    fn has_invoke(
        &self,
        call: &IntrinsicCall<'_, 'db>,
        class: Option<TypeId<'db>>,
        nullable: bool,
    ) -> bool {
        let takes = |candidate: &ResolvedName<'db>, extension: bool| {
            self.judge(candidate, &|signature, written| {
                if !signature.operator || !self.contexts_fit(signature, written, call.at) {
                    return false;
                }
                let Callable::Function(params) = &signature.callable else {
                    return false;
                };
                let receiver_matches = match (extension, signature.receiver) {
                    (false, None) => true,
                    (true, Some(ty)) => {
                        let accepts_null = self.accepts_null(signature, written, ty);
                        (!nullable || accepts_null)
                            && class.is_none_or(|class| {
                                self.every_bound(signature, written, ty, &|bound| {
                                    self.is_subclass(class, bound)
                                })
                            })
                    }
                    _ => false,
                };
                receiver_matches && self.takes_argument(signature, written, params, call)
            })
            .unwrap_or(false)
        };
        if !nullable
            && let Some(class) = class
            && crate::members_over_type_closure(self.db, class, "invoke", self.fim.file)
                .iter()
                .any(|candidate| {
                    let accessible = match candidate {
                        ResolvedName::Member {
                            owner,
                            member_index,
                        } => {
                            let decl = vlie_declaration_index::type_decl_from(
                                self.db,
                                self.fim.file,
                                *owner,
                            );
                            decl.member(self.db, *member_index).is_some_and(|member| {
                                if member.modifiers.contains(Modifiers::STATIC) {
                                    return false;
                                }
                                let enclosing = crate::enclosing_type_ids(self.db, self.func);
                                match member.visibility {
                                    Visibility::Private => enclosing.contains(owner),
                                    Visibility::Protected => {
                                        enclosing.iter().any(|&inside| {
                                            self.is_subclass(inside, *owner)
                                                && self.is_subclass(class, inside)
                                        }) || (vlie_declaration_index::declaring_language(
                                            self.db,
                                            vlie_declaration_index::ClassViewKey::of_file(
                                                self.db,
                                                self.fim.file,
                                            ),
                                            *owner,
                                        ) == Some(vlie_salsa::Language::Java)
                                            && owner.fqn(self.db).package
                                                == crate::resolve::shared::package_to_string(
                                                    &self.fim.package,
                                                ))
                                    }
                                    _ => true,
                                }
                            })
                        }
                        _ => false,
                    };
                    accessible && takes(candidate, false)
                })
        {
            return true;
        }
        !self
            .written_extensions(call.at, "invoke", &|candidate| takes(candidate, true))
            .is_empty()
    }

    /// An unconstrained type parameter can be instantiated with a nullable
    /// type, provided all its upper bounds also allow null.
    fn accepts_null(
        &self,
        signature: &Signature<'_>,
        written: &Written<'_, 'db>,
        ty: &TypeRef,
    ) -> bool {
        let mut pending = vec![ty];
        let mut unread = signature.type_params.clone();
        while let Some(ty) = pending.pop() {
            let expanded = self.expand_written_alias(signature, written, ty);
            match expanded.as_ref().unwrap_or(ty).unannotated() {
                TypeRef::Named {
                    nullable: Nullability::Nullable,
                    ..
                }
                | TypeRef::TypeVariable {
                    nullable: Nullability::Nullable,
                    ..
                } => {}
                TypeRef::Named {
                    qualifier, name, ..
                } if qualifier.is_empty()
                    && signature
                        .type_params
                        .iter()
                        .any(|(param, _)| *param == name) =>
                {
                    if let Some(at) = unread.iter().position(|(param, _)| *param == name) {
                        pending.extend(unread.swap_remove(at).1);
                    }
                }
                _ => return false,
            }
        }
        true
    }

    /// Whether a parameter of the type `ty` takes `value`, the value of the
    /// argument `expr`, or of a receiver, which takes no type from context.
    fn accepts(
        &self,
        signature: &Signature<'_>,
        written: &Written<'_, 'db>,
        ty: &TypeRef,
        expr: Option<ExprId<'db>>,
        value: &Constant,
    ) -> bool {
        if let TypeRef::Primitive(primitive) = ty.unannotated() {
            use vlie_item_tree::PrimitiveType as P;
            use vlie_type_model::PrimitiveType as T;
            let target = KotlinConstType::Primitive(match primitive {
                P::Boolean => T::Boolean,
                P::Byte => T::Byte,
                P::Short => T::Short,
                P::Int => T::Int,
                P::Long => T::Long,
                P::Float => T::Float,
                P::Double => T::Double,
                P::Char => T::Char,
                P::Void => return false,
            });
            return match expr {
                Some(expr) => self.in_type(expr, value, target).is_some(),
                None => KotlinConstType::of(value) == target,
            };
        }
        let own = self.builtin_type_id(value);
        self.every_bound(signature, written, ty, &|bound| match (
            builtin_const_type(self.db, bound),
            expr,
        ) {
            (Some(target), Some(expr)) => self.in_type(expr, value, target).is_some(),
            (Some(target), None) => target == KotlinConstType::of(value),
            (None, _) => own.is_none_or(|own| self.is_subclass(own, bound)),
        })
    }

    /// Whether `holds` for the class `ty` names, or for those the bounds of
    /// the type parameter it names do. A name that means no class known here
    /// holds.
    fn every_bound(
        &self,
        signature: &Signature<'_>,
        written: &Written<'_, 'db>,
        ty: &TypeRef,
        holds: &dyn Fn(TypeId<'db>) -> bool,
    ) -> bool {
        let mut pending = vec![ty];
        // Each parameter is read once, so bounds that form a loop end.
        let mut unread = signature.type_params.clone();
        while let Some(ty) = pending.pop() {
            let expanded = self.expand_written_alias(signature, written, ty);
            let ty = non_null_type_ref(expanded.as_ref().unwrap_or(ty));
            if let TypeRef::Function { .. } | TypeRef::Array { .. } = ty.as_ref() {
                return false;
            }
            if let TypeRef::Named {
                qualifier, name, ..
            } = ty.as_ref()
                && qualifier.is_empty()
                && signature
                    .type_params
                    .iter()
                    .any(|(param, _)| *param == name)
            {
                if let Some(at) = unread.iter().position(|(param, _)| *param == name) {
                    pending.extend(unread.swap_remove(at).1);
                }
                continue;
            }
            if self
                .written_class(&ty, written)
                .is_some_and(|class| !holds(class))
            {
                return false;
            }
        }
        true
    }

    /// Expand a written alias where the signature is declared, keeping the
    /// declaration's own type parameters in scope.
    fn expand_written_alias(
        &self,
        signature: &Signature<'_>,
        written: &Written<'_, 'db>,
        ty: &TypeRef,
    ) -> Option<TypeRef> {
        let enclosing = written.class.map_or_else(Vec::new, |class| {
            vlie_declarations_kotlin::class_and_enclosing(self.db, class)
        });
        let parameters: Vec<_> = signature
            .type_params
            .iter()
            .map(|(name, _)| name.as_str())
            .collect();
        let scope = vlie_declaration_index::TypeScope {
            own_parameters: &parameters,
            ..vlie_declaration_index::TypeScope::in_classes(
                self.db,
                written.imports.file,
                &enclosing,
            )
        };
        let alias = vlie_declarations_kotlin::type_alias_in_declaration_scope(self.db, scope, ty)?;
        vlie_declarations_kotlin::expand_type_alias_loc(self.db, scope.file, alias, ty)
    }

    fn written_class(&self, ty: &TypeRef, written: &Written<'_, 'db>) -> Option<TypeId<'db>> {
        match written.class {
            Some(class) => crate::resolve_type_ref_to_id_in_class_scope(
                self.db,
                written.imports,
                ty,
                &class.fqn(self.db).class_path,
            ),
            None => crate::resolve_type_ref_to_id(self.db, written.imports, ty),
        }
    }

    /// Whether `class` is `of` or inherits from it, as every class does from
    /// `Any`.
    fn is_subclass(&self, class: TypeId<'db>, of: TypeId<'db>) -> bool {
        let name = of.fqn(self.db);
        if name.package.as_str() == "kotlin"
            && matches!(&name.class_path[..], [any] if any == "Any")
        {
            return true;
        }
        let view = vlie_declaration_index::ClassViewKey::of_file(self.db, self.fim.file);
        let mut seen = vec![class];
        let mut next = 0;
        while let Some(&class) = seen.get(next) {
            if class == of {
                return true;
            }
            next += 1;
            let supertypes = crate::direct_supertypes_in(self.db, view, class);
            for above in supertypes.iter() {
                if !seen.contains(&above) {
                    seen.push(above);
                }
            }
        }
        false
    }
}
