// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Recording and configurable [`BodyInferenceProvider`] substitutes for
//! testing cold-path body-inference hook dispatch across
//! `vlie-inference-interface` and `vlie-type-hierarchy`.

use std::sync::Arc;

use parking_lot::Mutex;
use vlie_declaration_index::{ClassViewKey, resolve_type_id_in_view};
use vlie_declaration_types::ItemLoc;
use vlie_hir_queries::{
    BodyOwner, ExprTypeMap, FunctionLoc, InferenceExtras, InferenceResult, InnerStep, SparseMap,
};
use vlie_inference_interface::body_inference_hooks::BodyInferenceProvider;
use vlie_item_tree::TypeRef;
use vlie_salsa::{Db, FileId, SourceFile, TypeId};
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeArg, TypeKind};

/// Full owned snapshot of a [`FunctionLoc`]'s identity, preserving file,
/// item path, body owner, and nested local/anonymous `inner_path`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FunctionLocKey {
    pub file: FileId,
    pub item_loc: Option<ItemLoc>,
    pub owner: BodyOwner,
    pub inner_path: Vec<InnerStep>,
}

impl FunctionLocKey {
    /// Captures the complete identity of `func`.
    pub fn of<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> Self {
        Self {
            file: func.file(db),
            item_loc: func.item_loc(db).cloned(),
            owner: func.owner(db),
            inner_path: func
                .inner_path(db)
                .as_deref()
                .map_or_else(Vec::new, |steps| steps.to_vec()),
        }
    }
}

/// Summary of every argument forwarded through a cold-path hook.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HookCall {
    AnonymousSupertype {
        func: FunctionLocKey,
        anon_index: u32,
    },
    OmittedMemberType {
        view_label: String,
        owner_fqn: String,
        member_index: u32,
        written: TypeRef,
    },
    InferredMemberReturnType {
        view_label: String,
        file: FileId,
        loc: ItemLoc,
        member_index: u32,
    },
    FnInferredReturnType {
        func: FunctionLocKey,
    },
    PropertyTypeFromBody {
        func: FunctionLocKey,
    },
    DeclaredMemberFunction {
        view_label: String,
        file: FileId,
        loc: ItemLoc,
        member_index: u32,
    },
    AsViewed {
        view_label: String,
        file: FileId,
        input_type: String,
        input_nullability: Nullability,
    },
    InferenceCyclic {
        func: FunctionLocKey,
    },
    FirstStageInference {
        func: FunctionLocKey,
    },
    CompletedLexicalAncestor {
        func: FunctionLocKey,
    },
    ImplicitReturnIsAcyclic {
        func: FunctionLocKey,
    },
}

static RECORDED_CALLS: Mutex<Vec<HookCall>> = Mutex::new(Vec::new());

/// Drains and returns every hook invocation recorded so far.
pub fn take_recorded_hook_calls() -> Vec<HookCall> {
    std::mem::take(&mut *RECORDED_CALLS.lock())
}

fn record(call: HookCall) {
    RECORDED_CALLS.lock().push(call);
}

fn view_label<'db>(db: &'db dyn Db, view: ClassViewKey<'db>) -> String {
    if view == ClassViewKey::POOL {
        "POOL".to_owned()
    } else {
        format!("{:?}", view.compilation_view(db))
    }
}

fn arg_summary<'db>(db: &'db dyn Db, arg: &TypeArg<'db>) -> String {
    match arg {
        TypeArg::Invariant(t) => format!("Inv({})", type_summary(db, *t)),
        TypeArg::Covariant(t) => format!("Out({})", type_summary(db, *t)),
        TypeArg::Contravariant(t) => format!("In({})", type_summary(db, *t)),
        TypeArg::Star => "*".to_owned(),
    }
}

fn type_summary<'db>(db: &'db dyn Db, ty: Type<'db>) -> String {
    let null = ty.nullability(db);
    let base = match ty.kind(db) {
        TypeKind::Primitive(p) => format!("Primitive({p:?})"),
        TypeKind::Applied { base, args, outer } => {
            let rendered_args: Vec<String> = args.iter().map(|a| arg_summary(db, a)).collect();
            let outer_str = outer
                .map(|o| type_summary(db, o))
                .unwrap_or_else(|| "None".to_owned());
            format!(
                "Applied({}<{}>, outer={})",
                base.fqn(db).display(),
                rendered_args.join(", "),
                outer_str
            )
        }
        TypeKind::Array(elem) => format!("Array({})", type_summary(db, *elem)),
        TypeKind::Unit => "Unit".to_owned(),
        TypeKind::Never => "Never".to_owned(),
        TypeKind::Error => "Error".to_owned(),
        other => format!("{other:?}"),
    };
    format!("{base}:{null:?}")
}

fn member_index_of<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> Option<u32> {
    match func.owner(db) {
        BodyOwner::Member(idx) => Some(idx),
        _ => None,
    }
}

fn result_with_anon<'db>(anon_index: u32, ty: Type<'db>) -> Arc<InferenceResult<'db>> {
    let extras = InferenceExtras {
        anonymous_supertypes: SparseMap::from_entries(vec![(anon_index, ty)]),
        ..InferenceExtras::default()
    };
    Arc::new(InferenceResult::new(
        ExprTypeMap::empty(),
        SparseMap::empty(),
        SparseMap::empty(),
        SparseMap::empty(),
        SparseMap::empty(),
        Vec::new(),
        extras,
    ))
}

fn mock_anonymous_supertype<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    anon_index: u32,
) -> Option<Type<'db>> {
    record(HookCall::AnonymousSupertype {
        func: FunctionLocKey::of(db, func),
        anon_index,
    });
    match anon_index {
        0 => Some(Type::new_primitive(db, PrimitiveType::Int)),
        1 => Some(Type::new_primitive(db, PrimitiveType::Long)),
        _ => None,
    }
}

fn mock_omitted_member_type<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
    member_index: u32,
    written: &TypeRef,
) -> Option<(FunctionLoc<'db>, Type<'db>)> {
    record(HookCall::OmittedMemberType {
        view_label: view_label(db, view),
        owner_fqn: owner.fqn(db).display(),
        member_index,
        written: written.clone(),
    });
    if !matches!(written, TypeRef::Error) {
        return None;
    }
    let vlie_salsa::DeclOrigin::Source(file_id) = owner.origin(db) else {
        return None;
    };
    let loc = FunctionLoc::of_member(db, file_id, ItemLoc::top_level(0), member_index);
    Some((loc, Type::new_primitive(db, PrimitiveType::Double)))
}

fn mock_inferred_member_return_type<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    file: SourceFile,
    loc: &ItemLoc,
    member_index: u32,
) -> Option<Type<'db>> {
    record(HookCall::InferredMemberReturnType {
        view_label: view_label(db, view),
        file: file.file_id(db),
        loc: loc.clone(),
        member_index,
    });
    (member_index == 2).then(|| Type::new_primitive(db, PrimitiveType::Boolean))
}

fn mock_fn_inferred_return_type<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> Option<Type<'db>> {
    let idx = member_index_of(db, func);
    record(HookCall::FnInferredReturnType {
        func: FunctionLocKey::of(db, func),
    });
    (idx == Some(3)).then(|| Type::new_primitive(db, PrimitiveType::Char))
}

fn mock_property_type_from_body<'db>(db: &'db dyn Db, body: FunctionLoc<'db>) -> Option<Type<'db>> {
    let idx = member_index_of(db, body);
    record(HookCall::PropertyTypeFromBody {
        func: FunctionLocKey::of(db, body),
    });
    (idx == Some(4)).then(|| Type::new_primitive(db, PrimitiveType::Float))
}

fn mock_declared_member_function<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    file: SourceFile,
    loc: &ItemLoc,
    member_index: u32,
) -> FunctionLoc<'db> {
    record(HookCall::DeclaredMemberFunction {
        view_label: view_label(db, view),
        file: file.file_id(db),
        loc: loc.clone(),
        member_index,
    });
    FunctionLoc::of_member(db, file.file_id(db), loc.clone(), member_index + 100)
}

fn mock_as_viewed<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    file: SourceFile,
    ty: Type<'db>,
) -> Type<'db> {
    record(HookCall::AsViewed {
        view_label: view_label(db, view),
        file: file.file_id(db),
        input_type: type_summary(db, ty),
        input_nullability: ty.nullability(db),
    });
    ty.with_top_nullability(db, Nullability::Nullable)
}

fn mock_inference_cyclic<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
) -> Arc<InferenceResult<'db>> {
    record(HookCall::InferenceCyclic {
        func: FunctionLocKey::of(db, func),
    });
    result_with_anon(0, Type::new_primitive(db, PrimitiveType::Byte))
}

fn mock_first_stage_inference<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
) -> Arc<InferenceResult<'db>> {
    record(HookCall::FirstStageInference {
        func: FunctionLocKey::of(db, func),
    });
    result_with_anon(1, Type::new_primitive(db, PrimitiveType::Short))
}

fn mock_completed_lexical_ancestor<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
) -> Arc<InferenceResult<'db>> {
    record(HookCall::CompletedLexicalAncestor {
        func: FunctionLocKey::of(db, func),
    });
    result_with_anon(2, Type::new_primitive(db, PrimitiveType::Int))
}

fn mock_implicit_return_is_acyclic<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> bool {
    let idx = member_index_of(db, func);
    record(HookCall::ImplicitReturnIsAcyclic {
        func: FunctionLocKey::of(db, func),
    });
    idx.is_some_and(|n| n % 2 == 0)
}

/// Builds a [`BodyInferenceProvider`] whose callbacks record every forwarded
/// argument into [`take_recorded_hook_calls`] and return deterministic results.
pub const fn recording_body_inference_provider() -> BodyInferenceProvider {
    BodyInferenceProvider {
        anonymous_supertype: mock_anonymous_supertype,
        omitted_member_type: mock_omitted_member_type,
        inferred_member_return_type: mock_inferred_member_return_type,
        fn_inferred_return_type: mock_fn_inferred_return_type,
        property_type_from_body: mock_property_type_from_body,
        declared_member_function: mock_declared_member_function,
        as_viewed: mock_as_viewed,
        inference_cyclic: mock_inference_cyclic,
        first_stage_inference: mock_first_stage_inference,
        completed_lexical_ancestor: mock_completed_lexical_ancestor,
        implicit_return_is_acyclic: mock_implicit_return_is_acyclic,
    }
}

// ============================================================================
// Configurable qualified-anonymous supertype provider substitute
// ============================================================================

/// One configured qualified-anonymous supertype entry, keyed by the full
/// creating [`FunctionLocKey`] and `anon_index` so distinct creator methods in
/// the same file never alias.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfiguredAnonSupertype {
    pub creator: FunctionLocKey,
    pub anon_index: u32,
    pub package: String,
    pub class_path: Vec<String>,
}

static ANON_SUPERTYPES: Mutex<Vec<ConfiguredAnonSupertype>> = Mutex::new(Vec::new());

/// Replaces the `(creator, anon_index) -> (package, class_path)` table
/// consulted by [`configurable_anonymous_supertype_provider`].
pub fn set_anonymous_supertypes(entries: Vec<ConfiguredAnonSupertype>) {
    *ANON_SUPERTYPES.lock() = entries;
}

/// Clears all entries registered via [`set_anonymous_supertypes`].
pub fn clear_anonymous_supertypes() {
    ANON_SUPERTYPES.lock().clear();
}

fn resolve_nested_fqn<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    package: &str,
    class_path: &[&str],
) -> Option<TypeId<'db>> {
    let (&first, rest) = class_path.split_first()?;
    let mut current = resolve_type_id_in_view(db, view, package, first)?;
    for seg in rest {
        current = vlie_declaration_index::declared_nested_type_id_in(db, view, current, seg)?;
    }
    Some(current)
}

fn configured_anonymous_supertype<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    anon_index: u32,
) -> Option<Type<'db>> {
    let bwsm = vlie_hir_queries::function_body(db, func);
    if !bwsm
        .body
        .anonymous_classes
        .get(anon_index as usize)
        .is_some_and(|info| info.qualified)
    {
        return None;
    }
    let key = FunctionLocKey::of(db, func);
    let view = ClassViewKey::of_file(db, key.file);
    let entries_cfg = ANON_SUPERTYPES.lock().clone();
    let entry = entries_cfg
        .iter()
        .find(|e| e.creator == key && e.anon_index == anon_index)?;
    let seg_refs: Vec<&str> = entry.class_path.iter().map(String::as_str).collect();
    let tid = resolve_nested_fqn(db, view, &entry.package, &seg_refs)?;
    Some(Type::new(
        db,
        TypeKind::Applied {
            base: tid,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    ))
}

fn empty_inference<'db>(_db: &'db dyn Db, _func: FunctionLoc<'db>) -> Arc<InferenceResult<'db>> {
    Arc::new(InferenceResult::new(
        ExprTypeMap::empty(),
        SparseMap::empty(),
        SparseMap::empty(),
        SparseMap::empty(),
        SparseMap::empty(),
        Vec::new(),
        InferenceExtras::default(),
    ))
}

fn default_omitted<'db>(
    _db: &'db dyn Db,
    _view: ClassViewKey<'db>,
    _owner: TypeId<'db>,
    _member_index: u32,
    _written: &TypeRef,
) -> Option<(FunctionLoc<'db>, Type<'db>)> {
    None
}

fn default_member_ret<'db>(
    _db: &'db dyn Db,
    _view: ClassViewKey<'db>,
    _file: SourceFile,
    _loc: &ItemLoc,
    _member_index: u32,
) -> Option<Type<'db>> {
    None
}

fn default_fn_ret<'db>(_db: &'db dyn Db, _func: FunctionLoc<'db>) -> Option<Type<'db>> {
    None
}

fn default_prop_type<'db>(_db: &'db dyn Db, _body: FunctionLoc<'db>) -> Option<Type<'db>> {
    None
}

fn default_declared_fn<'db>(
    db: &'db dyn Db,
    _view: ClassViewKey<'db>,
    file: SourceFile,
    loc: &ItemLoc,
    member_index: u32,
) -> FunctionLoc<'db> {
    FunctionLoc::of_member(db, file.file_id(db), loc.clone(), member_index)
}

fn default_as_viewed<'db>(
    _db: &'db dyn Db,
    _view: ClassViewKey<'db>,
    _file: SourceFile,
    ty: Type<'db>,
) -> Type<'db> {
    ty
}

fn default_acyclic<'db>(_db: &'db dyn Db, _func: FunctionLoc<'db>) -> bool {
    true
}

/// Builds a [`BodyInferenceProvider`] whose `anonymous_supertype` resolves
/// qualified anonymous creations from [`set_anonymous_supertypes`] and leaves
/// all other hooks at their inert defaults.
pub const fn configurable_anonymous_supertype_provider() -> BodyInferenceProvider {
    BodyInferenceProvider {
        anonymous_supertype: configured_anonymous_supertype,
        omitted_member_type: default_omitted,
        inferred_member_return_type: default_member_ret,
        fn_inferred_return_type: default_fn_ret,
        property_type_from_body: default_prop_type,
        declared_member_function: default_declared_fn,
        as_viewed: default_as_viewed,
        inference_cyclic: empty_inference,
        first_stage_inference: empty_inference,
        completed_lexical_ancestor: empty_inference,
        implicit_return_is_acyclic: default_acyclic,
    }
}
