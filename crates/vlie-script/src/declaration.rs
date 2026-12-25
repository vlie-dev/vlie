// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A declaration as a script reads it: the extension data model's fields and
//! the service's answers about it.

use std::sync::{Arc, OnceLock};

use allocative::Allocative;
use smol_str::SmolStr;
use starlark::any::ProvidesStaticType;
use starlark::environment::{Methods, MethodsBuilder, MethodsStatic};
use starlark::eval::Evaluator;
use starlark::values::list::AllocList;
use starlark::values::structs::AllocStruct;
use starlark::values::{Heap, NoSerialize, StarlarkValue, Value, ValueLike, starlark_value};
use starlark::{starlark_module, starlark_simple_value};
use vlie_common::Language;
use vlie_def::ClassViewKey;
use vlie_ext_abi::{AnnotationDecl, Declaration, ImportDecl, ParamDecl, TypeParamDecl};
use vlie_salsa::VlieDatabase;
use vlie_service::{DefKind, Destination, PartKind, ReferenceKind};
use vlie_starlark::values;

use crate::key::{Key, Member, kind_name};
use crate::paged::{Limit, Page, sorted_page};
use crate::place::Place;
use crate::run::{Run, refuse};

/// What a declaration says about itself, read once per value.
#[derive(Debug)]
pub(crate) struct Described {
    pub(crate) kind: &'static str,
    pub(crate) name: SmolStr,
    /// The data model's form, `None` for a local, an anonymous class and
    /// their members.
    model: Option<Model>,
}

/// A declaration's form in the extension data model.
#[derive(Clone, Debug)]
enum Model {
    Declaration(Declaration),
    /// A parameter, or a record's component.
    Parameter(ParamDecl),
    TypeParameter(TypeParamDecl),
    Annotation(AnnotationDecl),
    Import(ImportDecl),
}

impl Model {
    fn params(&self) -> &[ParamDecl] {
        match self {
            Model::Declaration(Declaration::Class(c)) => &c.record_components,
            Model::Declaration(Declaration::Method(m)) => &m.params,
            Model::Declaration(Declaration::Constructor(k)) => &k.params,
            Model::Declaration(Declaration::Function(f)) => &f.params,
            _ => &[],
        }
    }

    fn type_params(&self) -> &[TypeParamDecl] {
        match self {
            Model::Declaration(Declaration::Class(c)) => &c.type_params,
            Model::Declaration(Declaration::Method(m)) => &m.type_params,
            Model::Declaration(Declaration::Constructor(k)) => &k.type_params,
            Model::Declaration(Declaration::Function(f)) => &f.type_params,
            Model::Declaration(Declaration::TypeAlias(a)) => &a.type_params,
            _ => &[],
        }
    }

    fn annotations(&self) -> &[AnnotationDecl] {
        match self {
            Model::Declaration(Declaration::Class(c)) => &c.annotations,
            Model::Declaration(Declaration::Method(m)) => &m.annotations,
            Model::Declaration(Declaration::Constructor(k)) => &k.annotations,
            Model::Declaration(Declaration::Field(f)) => &f.annotations,
            Model::Declaration(Declaration::Property(p)) => &p.annotations,
            Model::Declaration(Declaration::Function(f)) => &f.annotations,
            Model::Declaration(Declaration::EnumConstant(c)) => &c.annotations,
            Model::Declaration(Declaration::TypeAlias(a)) => &a.annotations,
            Model::Parameter(p) => &p.annotations,
            Model::TypeParameter(_) | Model::Annotation(_) | Model::Import(_) => &[],
        }
    }

    fn imports(&self) -> &[ImportDecl] {
        match self {
            Model::Declaration(Declaration::Class(c)) => &c.imports,
            _ => &[],
        }
    }

    /// The parts of `kind`, in the data model's order.
    fn parts(&self, kind: PartKind) -> Vec<Model> {
        match kind {
            PartKind::Parameter => self
                .params()
                .iter()
                .cloned()
                .map(Model::Parameter)
                .collect(),
            PartKind::TypeParameter => {
                let params = self.type_params().iter().cloned();
                params.map(Model::TypeParameter).collect()
            }
            PartKind::Annotation => {
                let annotations = self.annotations().iter().cloned();
                annotations.map(Model::Annotation).collect()
            }
            PartKind::Import => self.imports().iter().cloned().map(Model::Import).collect(),
        }
    }

    /// The name that tells a part from the others of its kind, `None` for a
    /// declaration of its own.
    fn part_name(&self) -> Option<&SmolStr> {
        match self {
            Model::Declaration(_) => None,
            Model::Parameter(p) => Some(&p.name),
            Model::TypeParameter(p) => Some(&p.name),
            Model::Annotation(a) => Some(a.qualified_name.as_ref().unwrap_or(&a.name)),
            Model::Import(i) => Some(&i.path),
        }
    }

    /// What a part says about itself, given the declaration it is of.
    fn describe_part(self, of: &Key) -> Option<Described> {
        let (kind, name) = match &self {
            Model::Declaration(_) => return None,
            Model::Parameter(p) => {
                let kind = if of.is_type() {
                    "record_component"
                } else {
                    "parameter"
                };
                (kind, p.name.clone())
            }
            Model::TypeParameter(p) => ("type_parameter", p.name.clone()),
            // A class of the kind `annotation` declares one.
            Model::Annotation(a) => ("annotation_use", a.name.clone()),
            Model::Import(i) => ("import", i.path.clone()),
        };
        Some(Described {
            kind,
            name,
            model: Some(self),
        })
    }

    /// Its fields, a plugin's handle and configuration left out.
    fn fields(&self) -> impl Iterator<Item = &'static str> {
        let fields = match self {
            Model::Declaration(Declaration::Class(_)) => values::CLASS_FIELDS,
            Model::Declaration(Declaration::Method(_)) => values::METHOD_FIELDS,
            Model::Declaration(Declaration::Constructor(_)) => values::CONSTRUCTOR_FIELDS,
            Model::Declaration(Declaration::Field(_)) => values::FIELD_FIELDS,
            Model::Declaration(Declaration::Property(_)) => values::PROPERTY_FIELDS,
            Model::Declaration(Declaration::Function(_)) => values::FUNCTION_FIELDS,
            Model::Declaration(Declaration::EnumConstant(_)) => values::ENUM_CONSTANT_FIELDS,
            Model::Declaration(Declaration::TypeAlias(_)) => values::TYPE_ALIAS_FIELDS,
            Model::Parameter(_) => values::PARAM_FIELDS,
            Model::TypeParameter(_) => values::TYPE_PARAM_FIELDS,
            Model::Annotation(_) => values::ANNOTATION_FIELDS,
            Model::Import(_) => values::IMPORT_FIELDS,
        };
        let shown = |field: &&'static str| !matches!(*field, "slot" | "config");
        fields.iter().copied().filter(shown)
    }
}

/// One declaration of one run.
#[derive(Debug, ProvidesStaticType, NoSerialize, Allocative)]
pub(crate) struct DeclarationValue {
    #[allocative(skip)]
    pub(crate) run: Arc<Run>,
    #[allocative(skip)]
    pub(crate) key: Key,
    #[allocative(skip)]
    described: OnceLock<Option<Arc<Described>>>,
}
starlark_simple_value!(DeclarationValue);

/// Which side of a call graph's edge makes the calls, whose file holds the
/// call sites.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Callers {
    /// The declarations the answer lists.
    Ends,
    /// The declaration asked about.
    Declaration,
}

/// The attributes every declaration has.
const COMMON: &[&str] = &[
    "kind", "name", "target", "location", "language", "owner", "type",
];

impl std::fmt::Display for DeclarationValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.described() {
            Ok(described) => write!(f, "<{} {}>", described.kind, described.name),
            Err(_) => f.write_str("<declaration>"),
        }
    }
}

impl DeclarationValue {
    pub(crate) fn new(run: &Arc<Run>, key: Key) -> Self {
        DeclarationValue {
            run: Arc::clone(run),
            key,
            described: OnceLock::new(),
        }
    }

    /// The part `key` names, whose description its declaration gave.
    fn part(run: &Arc<Run>, key: Key, described: Option<Described>) -> Self {
        DeclarationValue {
            run: Arc::clone(run),
            key,
            described: described
                .map(|described| Some(Arc::new(described)))
                .map_or_else(OnceLock::new, OnceLock::from),
        }
    }

    /// What the declaration is, read from the snapshot the first time.
    pub(crate) fn described(&self) -> starlark::Result<Arc<Described>> {
        let found = match self.described.get() {
            Some(found) => found,
            None => {
                self.run.charge("declaration")?;
                let read = self.run.read(|db| describe(&self.key, db).map(Arc::new))?;
                self.described.get_or_init(|| read)
            }
        };
        found
            .clone()
            .ok_or_else(|| refuse("the declaration has no name"))
    }

    fn attribute<'v>(&self, name: &str, heap: Heap<'v>) -> starlark::Result<Option<Value<'v>>> {
        let run = &self.run;
        Ok(Some(match name {
            "kind" => heap.alloc(self.described()?.kind),
            "name" => heap.alloc(self.described()?.name.as_str()),
            "language" => heap.alloc(language_name(run.read(|db| self.key.language(db))?)),
            "target" => {
                run.charge("declaration.target")?;
                optional(run.read(|db| self.key.target(run, db))?, |t| {
                    heap.alloc(t.as_str())
                })
            }
            "location" => {
                run.charge("declaration.location")?;
                optional(run.read(|db| self.key.place(run, db))?, |place| {
                    place.alloc(heap)
                })
            }
            "owner" => {
                run.charge("declaration.owner")?;
                optional(run.read(|db| self.key.owner(db))?, |key| {
                    heap.alloc(DeclarationValue::new(run, key))
                })
            }
            "type" => {
                run.charge("declaration.type")?;
                let ty =
                    run.read(|db| vlie_service::declaration_type(db, &self.key.symbol(db)?))?;
                match (ty, &self.described()?.model) {
                    (Some(ty), _) => values::type_value(heap, &ty),
                    // A parameter without a body has only its written type.
                    (None, Some(Model::Parameter(p))) => values::type_value(heap, &p.ty),
                    (None, _) => Value::new_none(),
                }
            }
            _ => match &self.described()?.model {
                Some(model) => return Ok(self.field(model, name, heap)),
                None => return Ok(None),
            },
        }))
    }

    /// The field `name` the data model gives the declaration's kind.
    fn field<'v>(&self, model: &Model, name: &str, heap: Heap<'v>) -> Option<Value<'v>> {
        if !model.fields().any(|field| field == name) {
            return None;
        }
        let parts = match name {
            "params" | "record_components" => Some(PartKind::Parameter),
            "type_params" => Some(PartKind::TypeParameter),
            "annotations" => Some(PartKind::Annotation),
            "imports" => Some(PartKind::Import),
            _ => None,
        };
        if let Some(kind) = parts {
            return Some(self.parts(model, kind, heap));
        }
        let declaration = match model {
            Model::Declaration(declaration) => declaration,
            Model::Parameter(p) => return values::param_field(heap, p, name),
            Model::TypeParameter(p) => return values::type_param_field(heap, p, name),
            Model::Annotation(a) => return values::annotation_field(heap, a, name),
            Model::Import(i) => return values::import_field(heap, i, name),
        };
        match declaration {
            Declaration::Class(class) => match name {
                "fields" | "methods" | "constructors" | "properties" => {
                    let member = |kind, slot| self.member(heap, kind, slot);
                    let list: Vec<Value<'v>> = match name {
                        "fields" => class
                            .fields
                            .iter()
                            .map(|f| member(Member::Field, f.slot))
                            .collect(),
                        "methods" => class
                            .methods
                            .iter()
                            .map(|m| member(Member::Function, m.slot))
                            .collect(),
                        "constructors" => class
                            .constructors
                            .iter()
                            .map(|k| member(Member::Constructor, k.slot))
                            .collect(),
                        _ => class
                            .properties
                            .iter()
                            .map(|p| member(Member::Property, p.slot))
                            .collect(),
                    };
                    Some(heap.alloc(AllocList(list)))
                }
                "nested" => {
                    let nested = class.nested.iter().filter_map(|n| self.nested(&n.name));
                    let list: Vec<Value<'v>> = nested.map(|value| heap.alloc(value)).collect();
                    Some(heap.alloc(AllocList(list)))
                }
                _ => values::class_field(heap, class, name),
            },
            Declaration::Method(m) => values::method_field(heap, m, name),
            Declaration::Constructor(k) => values::constructor_field(heap, k, name),
            Declaration::Field(f) => values::field_field(heap, f, name),
            Declaration::Property(p) => values::property_field(heap, p, name),
            Declaration::Function(f) => values::function_field(heap, f, name),
            Declaration::EnumConstant(c) => values::enum_constant_field(heap, c, name),
            Declaration::TypeAlias(a) => values::type_alias_field(heap, a, name),
        }
    }

    /// The declaration's parts of one kind, each a declaration too.
    fn parts<'v>(&self, model: &Model, kind: PartKind, heap: Heap<'v>) -> Value<'v> {
        let parts: Vec<Value<'v>> = model
            .parts(kind)
            .into_iter()
            .zip(0..)
            .filter_map(|(part, index)| {
                let key = self.key.part((kind, index), part.part_name()?.clone());
                let described = part.describe_part(&self.key);
                Some(heap.alloc(DeclarationValue::part(&self.run, key, described)))
            })
            .collect();
        heap.alloc(AllocList(parts))
    }

    fn member<'v>(&self, heap: Heap<'v>, kind: Member, index: u32) -> Value<'v> {
        let key = match &self.key {
            Key::Named { origin, fqn, .. } => Key::Named {
                origin: origin.clone(),
                fqn: fqn.clone(),
                member: Some((kind, index)),
            },
            // Neither has members in the data model.
            other @ (Key::Site { .. } | Key::Part { .. }) => other.clone(),
        };
        heap.alloc(DeclarationValue::new(&self.run, key))
    }

    fn nested(&self, name: &str) -> Option<DeclarationValue> {
        let Key::Named { origin, fqn, .. } = &self.key else {
            return None;
        };
        let mut class_path = fqn.class_path.to_vec();
        class_path.push(name.into());
        let fqn = vlie_salsa::FqName::new(fqn.package.clone(), class_path.into());
        let key = Key::Named {
            origin: origin.clone(),
            fqn,
            member: None,
        };
        Some(DeclarationValue::new(&self.run, key))
    }

    /// Answers `query` with the declaration's symbol, a list of keys.
    fn related<'v>(
        &self,
        call: &'static str,
        limit: i32,
        eval: &Evaluator<'v, '_, '_>,
        query: impl for<'db> FnOnce(&'db VlieDatabase, &DefKind<'db>) -> Vec<Key>,
    ) -> starlark::Result<Value<'v>> {
        let limit = Limit::new(limit)?;
        self.run.enter(call, eval)?;
        let heap = eval.heap();
        let page = self.run.read(|db| {
            let keys = self
                .key
                .symbol(db)
                .map(|symbol| query(db, &symbol))
                .unwrap_or_default();
            sorted_page(keys, limit, |key| key.order(&self.run, db))
        })?;
        Ok(page.alloc(&self.run, heap, |key| {
            heap.alloc(DeclarationValue::new(&self.run, key))
        }))
    }

    /// The other ends of the declaration's calls, each with its call sites.
    fn calls<'v>(
        &self,
        call: &'static str,
        limit: i32,
        eval: &Evaluator<'v, '_, '_>,
        query: fn(&dyn vlie_salsa::Db, &DefKind<'_>) -> Vec<vlie_service::Call>,
        callers: Callers,
    ) -> starlark::Result<Value<'v>> {
        let limit = Limit::new(limit)?;
        self.run.enter(call, eval)?;
        let heap = eval.heap();
        let run = &self.run;
        let page = run.read(|db| {
            let symbol = self.key.symbol(db);
            // Nothing calls a parameter or a local, which the call hierarchy
            // of an editor doesn't offer either.
            let Some(symbol) =
                symbol.filter(|symbol| vlie_service::callable_item(db, symbol).is_some())
            else {
                return sorted_page(Vec::new(), limit, |_| ());
            };
            // The call sites are in the caller's file.
            let own = vlie_service::destination(db, None, &symbol);
            let ends = query(db, &symbol)
                .into_iter()
                .filter_map(|call| {
                    let end = &call.item;
                    let key = match end.symbol.as_ref().and_then(|id| id.resolve(db)) {
                        Some(symbol) => Key::of(db, &symbol)?,
                        None => Key::to(db, &end.target)?,
                    };
                    let caller = match callers {
                        Callers::Ends => Some(&end.target),
                        Callers::Declaration => own.as_ref(),
                    };
                    let sites = match caller {
                        Some(Destination::Workspace(target)) => {
                            let file = db.lookup_file(target.file)?;
                            let place =
                                |range: &rowan::TextRange| Place::in_file(run, db, file, *range);
                            let mut sites: Vec<Place> =
                                call.from_ranges.iter().map(place).collect();
                            sites.sort();
                            sites
                        }
                        _ => Vec::new(),
                    };
                    let total = sites.len();
                    Some((key, Page::new(sites, total, limit)))
                })
                .collect();
            sorted_page(ends, limit, |(key, _)| key.order(run, db))
        })?;
        Ok(page.alloc(run, heap, |(key, sites)| {
            let declaration = heap.alloc(DeclarationValue::new(run, key));
            let (sites, count) = sites.alloc_parts(run, heap, |site| site.alloc(heap));
            heap.alloc(AllocStruct(
                [("declaration", declaration), ("sites", sites)]
                    .into_iter()
                    .chain(count),
            ))
        }))
    }
}

fn optional<'v, T>(value: Option<T>, alloc: impl FnOnce(T) -> Value<'v>) -> Value<'v> {
    value.map_or_else(Value::new_none, alloc)
}

/// The language's name as a script reads it.
pub(crate) fn language_name(language: Language) -> &'static str {
    match language {
        Language::Java => "java",
        Language::Kotlin => "kotlin",
        Language::KotlinScript => "kotlin_script",
        Language::Unknown | Language::Groovy | Language::Scala | Language::Clojure => "unknown",
    }
}

fn describe(key: &Key, db: &VlieDatabase) -> Option<Described> {
    let (fqn, member) = match key {
        Key::Named { fqn, member, .. } => (fqn, member),
        Key::Site { kind, name, .. } => {
            return Some(Described {
                kind,
                name: name.clone(),
                model: None,
            });
        }
        Key::Part { of, part, .. } => {
            let (kind, index) = *part;
            let parts = describe(of, db)?.model?.parts(kind);
            return parts.into_iter().nth(index as usize)?.describe_part(of);
        }
    };
    let symbol = key.symbol(db)?;
    let view = ClassViewKey::POOL;
    let declaration = match &symbol {
        DefKind::Type(tid) => vlie_def::class_declaration(db, view, *tid)
            .map(|class| Declaration::Class(Box::new(class))),
        DefKind::Function(m)
        | DefKind::Field(m)
        | DefKind::Property(m)
        | DefKind::Constructor(m) => {
            vlie_def::declared_member_declaration(db, view, m.owner, m.index)
        }
        _ => None,
    };
    let (kind, name) = match &declaration {
        Some(Declaration::Class(c)) => (c.kind.as_str(), c.name.clone()),
        Some(Declaration::Method(m)) => ("method", m.name.clone()),
        Some(Declaration::Constructor(_)) => ("constructor", simple_name(fqn)),
        Some(Declaration::Field(f)) => ("field", f.name.clone()),
        Some(Declaration::Property(p)) => ("property", p.name.clone()),
        Some(Declaration::Function(f)) => ("function", f.name.clone()),
        Some(Declaration::EnumConstant(c)) => ("enum_constant", c.name.clone()),
        Some(Declaration::TypeAlias(a)) => ("type_alias", a.name.clone()),
        // A class or member inside a body has no form in the data model.
        None => match member {
            None => {
                let DefKind::Type(tid) = symbol else {
                    return None;
                };
                let item = vlie_service::type_item(db, tid)?;
                (kind_name(item.kind), item.name)
            }
            Some((kind, _)) => {
                let item = vlie_service::callable_item(db, &symbol);
                let kind = match kind {
                    Member::Function => "method",
                    Member::Field => "field",
                    Member::Property => "property",
                    Member::Constructor => "constructor",
                };
                (
                    kind,
                    item.map_or_else(|| simple_name(fqn), |item| item.name),
                )
            }
        },
    };
    Some(Described {
        kind,
        name,
        model: declaration.map(Model::Declaration),
    })
}

fn simple_name(fqn: &vlie_salsa::FqName) -> SmolStr {
    fqn.class_path.last().cloned().unwrap_or_default()
}

#[starlark_value(type = "declaration")]
impl<'v> StarlarkValue<'v> for DeclarationValue {
    fn get_methods() -> Option<&'static Methods> {
        static METHODS: MethodsStatic = MethodsStatic::new("declaration", declaration_methods);
        Some(METHODS.methods())
    }

    fn get_attr(&self, name: &str, heap: Heap<'v>) -> Option<Value<'v>> {
        // The trait gives an attribute no error. A read fails only when the
        // run is stopping, and then its own error is what the caller gets.
        self.attribute(name, heap).ok().flatten()
    }

    fn dir_attr(&self) -> Vec<String> {
        let described = self.described().ok();
        let model = described.as_ref().and_then(|d| d.model.as_ref());
        let own = model.into_iter().flat_map(Model::fields);
        COMMON
            .iter()
            .copied()
            .chain(own.filter(|field| !COMMON.contains(field)))
            .map(str::to_owned)
            .collect()
    }

    fn equals(&self, other: Value<'v>) -> starlark::Result<bool> {
        Ok(other
            .downcast_ref::<DeclarationValue>()
            .is_some_and(|other| other.key == self.key))
    }

    fn write_hash(
        &self,
        hasher: &mut starlark::collections::StarlarkHasher,
    ) -> starlark::Result<()> {
        std::hash::Hash::hash(&self.key, hasher);
        Ok(())
    }
}

/// The word a script reads for how a reference uses its symbol.
fn reference_kind(kind: ReferenceKind) -> &'static str {
    match kind {
        ReferenceKind::Read => "read",
        ReferenceKind::Write => "write",
        ReferenceKind::Import => "import",
        ReferenceKind::TypeRef => "type",
        ReferenceKind::Operator => "operator",
        ReferenceKind::Declaration => "declaration",
    }
}

#[starlark_module]
fn declaration_methods(builder: &mut MethodsBuilder) {
    /// Its references, without the declaration itself.
    fn refs<'v>(
        this: &DeclarationValue,
        #[starlark(require = named, default = 1000)] limit: i32,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<Value<'v>> {
        let limit = Limit::new(limit)?;
        this.run.enter("declaration.refs", eval)?;
        let run = &this.run;
        let page = run.read(|db| {
            let references = this
                .key
                .symbol(db)
                .map(|symbol| vlie_service::find_references(db, &symbol, false))
                .unwrap_or_default();
            let places = references
                .into_iter()
                .filter_map(|reference| {
                    let file = db.lookup_file(reference.file)?;
                    let place = Place::in_file(run, db, file, reference.range);
                    Some((place, reference_kind(reference.kind)))
                })
                .collect();
            sorted_page(places, limit, Clone::clone)
        })?;
        let heap = eval.heap();
        Ok(page.alloc(run, heap, |(place, kind)| {
            heap.alloc(AllocStruct([
                ("location", place.alloc(heap)),
                ("kind", heap.alloc(kind)),
            ]))
        }))
    }

    /// The types that extend it, or the members that override it.
    fn impls<'v>(
        this: &DeclarationValue,
        #[starlark(require = named, default = 1000)] limit: i32,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<Value<'v>> {
        this.related("declaration.impls", limit, eval, |db, symbol| {
            vlie_service::implementations(db, ClassViewKey::POOL, symbol)
                .iter()
                .filter_map(|target| Key::at(db, target))
                .collect()
        })
    }

    /// The declarations that call it, with the call sites.
    fn callers<'v>(
        this: &DeclarationValue,
        #[starlark(require = named, default = 1000)] limit: i32,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<Value<'v>> {
        this.calls(
            "declaration.callers",
            limit,
            eval,
            vlie_service::incoming_calls,
            Callers::Ends,
        )
    }

    /// The declarations it calls, with the call sites.
    fn callees<'v>(
        this: &DeclarationValue,
        #[starlark(require = named, default = 1000)] limit: i32,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<Value<'v>> {
        this.calls(
            "declaration.callees",
            limit,
            eval,
            vlie_service::outgoing_calls,
            Callers::Declaration,
        )
    }

    /// Its direct supertypes.
    fn supertypes<'v>(
        this: &DeclarationValue,
        #[starlark(require = named, default = 1000)] limit: i32,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<Value<'v>> {
        this.require_type("supertypes")?;
        this.related("declaration.supertypes", limit, eval, |db, symbol| {
            types(db, symbol, vlie_service::supertypes)
        })
    }

    /// Its direct subtypes.
    fn subtypes<'v>(
        this: &DeclarationValue,
        #[starlark(require = named, default = 1000)] limit: i32,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<Value<'v>> {
        this.require_type("subtypes")?;
        this.related("declaration.subtypes", limit, eval, |db, symbol| {
            types(db, symbol, vlie_service::subtypes)
        })
    }

    /// The editor's hover text for its name.
    fn hover<'v>(
        this: &DeclarationValue,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<Value<'v>> {
        this.run.enter("declaration.hover", eval)?;
        let hover = this.run.read(|db| {
            // A name in a header has the hover of its own place.
            let place = this
                .key
                .destination(db)
                .or_else(|| vlie_service::destination(db, None, &this.key.symbol(db)?));
            match place? {
                Destination::Workspace(target) => {
                    let file = db.lookup_file(target.file)?;
                    vlie_service::hover(db, file, target.focus_range.start())
                }
                Destination::Library(library) => vlie_service::library::library_hover(
                    db,
                    &library.document,
                    library.focus_range.start(),
                ),
            }
        })?;
        let heap = eval.heap();
        Ok(optional(hover, |hover| heap.alloc(hover.markdown)))
    }
}

/// The types `related` gives for the type `symbol`.
fn types<'db>(
    db: &'db VlieDatabase,
    symbol: &DefKind<'db>,
    related: impl FnOnce(
        &'db dyn vlie_salsa::Db,
        vlie_salsa::TypeId<'db>,
    ) -> Vec<vlie_salsa::TypeId<'db>>,
) -> Vec<Key> {
    let DefKind::Type(tid) = symbol else {
        return Vec::new();
    };
    related(db, *tid)
        .into_iter()
        .filter_map(|tid| Key::of(db, &DefKind::Type(tid)))
        .collect()
}

impl DeclarationValue {
    fn require_type(&self, call: &str) -> starlark::Result<()> {
        let is_type = match self.key {
            // An annotation and an import name a type.
            Key::Part { .. } => self
                .run
                .read(|db| matches!(self.key.symbol(db), Some(DefKind::Type(_))))?,
            _ => self.key.is_type(),
        };
        if is_type {
            return Ok(());
        }
        let described = self.described()?;
        Err(refuse(format!(
            "`{call}` needs a type, and `{}` is a {}",
            described.name, described.kind
        )))
    }
}
