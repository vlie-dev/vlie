// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Helpers that look a name up at a marked place of a source text and spell
//! what it names.

use std::collections::BTreeMap;
use std::sync::Arc;

use vlie_declaration_types::MemberDeclKind;
use vlie_hir_queries::{
    BindingId, BodyWithSourceMap, Expr, FunctionLoc, Path, ScopeIdx, function_body,
};
use vlie_item_tree::MemberItem;
use vlie_name_resolution::{
    FileImportMap, Namespace, PathResolution, ResolvedName, UseSite, WrittenFacts, file_import_map,
};
use vlie_salsa::{Db, DeclOrigin, FileId, Language, SourceFile, TestDb, TypeId};

/// What a test asks of a lookup.
#[derive(Copy, Clone, Debug)]
pub enum Ask {
    /// `resolve_name_in_body`.
    Name(Namespace),
    /// `resolve_name_in_body_any`, whatever the visibility.
    Any(Namespace),
    /// `resolve_reference_name_in_body`, a Kotlin `::name`.
    Reference(Namespace),
    /// `resolve_callee_in_body`.
    Callee,
    /// `resolve_kotlin_variable_in_body`.
    Read,
    /// `resolve_kotlin_variable_in_body_for_use` of a plain assignment.
    Write,
    /// `resolve_kotlin_variable_in_body_any`, whatever the visibility.
    ReadAny,
    /// `resolve_kotlin_variable_in_body_any_for_use` of a plain assignment.
    WriteAny,
}

pub const VALUE: Ask = Ask::Name(Namespace::Value);
pub const TYPE: Ask = Ask::Name(Namespace::Type);
pub const BOTH: Ask = Ask::Name(Namespace::Both);

/// A place in a body to look names up from, with what the lookups read.
pub struct Place<'db> {
    pub db: &'db TestDb,
    pub func: FunctionLoc<'db>,
    pub scope: ScopeIdx<'db>,
    pub body: Arc<BodyWithSourceMap<'db>>,
    pub imports: Arc<FileImportMap<'db>>,
}

impl<'db> Place<'db> {
    /// The place of the call `here()` in `sf`.
    pub fn here(db: &'db TestDb, sf: SourceFile) -> Self {
        Self::of_call(db, sf, "here")
    }

    /// The place of the call `marker()` in `sf`.
    pub fn of_call(db: &'db TestDb, sf: SourceFile, marker: &str) -> Self {
        for func in vlie_hir_queries::file_functions(db.db(), sf) {
            let body = function_body(db.db(), func);
            let call = body.body.exprs.iter().find(|(_, expr)| {
                matches!(expr, Expr::Call { receiver: None, method_name, .. } if method_name == marker)
            });
            if let Some((id, _)) = call {
                return Self {
                    db,
                    func,
                    scope: body.scopes.scope_of(id),
                    imports: file_import_map(db.db(), sf),
                    body,
                };
            }
        }
        panic!("no call `{marker}()` in the file");
    }

    pub fn site(&self) -> UseSite<'_, 'db> {
        UseSite {
            imports: &self.imports,
            func: self.func,
            body: &self.body,
            scope: self.scope,
        }
    }

    /// What `name` names here, as [`spell`] writes it.
    pub fn names(&self, name: &str, ask: Ask) -> Vec<String> {
        self.spelled(&self.resolve(name, ask))
    }

    pub fn spelled(&self, names: &[ResolvedName<'db>]) -> Vec<String> {
        names
            .iter()
            .map(|name| spell(self.db.db(), self.func, name))
            .collect()
    }

    pub fn resolve(&self, name: &str, ask: Ask) -> Vec<ResolvedName<'db>> {
        let db = self.db.db();
        let (map, func, body, scope) = (&*self.imports, self.func, &*self.body, self.scope);
        let facts = &WrittenFacts;
        use vlie_name_resolution as r;
        match ask {
            Ask::Name(ns) => r::resolve_name_in_body(db, map, func, body, scope, name, ns, facts),
            Ask::Any(ns) => {
                r::resolve_name_in_body_any(db, map, func, body, scope, name, ns, facts)
            }
            Ask::Reference(ns) => {
                r::resolve_reference_name_in_body(db, map, func, body, scope, name, ns, facts)
            }
            Ask::Callee => r::resolve_callee_in_body(db, map, func, body, scope, name, facts),
            Ask::Read => {
                r::resolve_kotlin_variable_in_body(db, map, func, body, scope, name, facts)
            }
            Ask::Write => r::resolve_kotlin_variable_in_body_for_use(
                db, map, func, body, scope, name, true, facts,
            ),
            Ask::ReadAny => {
                r::resolve_kotlin_variable_in_body_any(db, map, func, body, scope, name, facts)
            }
            Ask::WriteAny => r::resolve_kotlin_variable_in_body_any_for_use(
                db, map, func, body, scope, name, true, facts,
            ),
        }
        .into_vec()
    }

    /// What the dotted `path` names here.
    pub fn path(&self, path: &str) -> PathResolution<'db> {
        let path = Path {
            segments: path.split('.').map(Into::into).collect(),
        };
        vlie_name_resolution::resolve_path(
            self.db.db(),
            &self.imports,
            self.func,
            &self.body,
            self.scope,
            &path,
            &WrittenFacts,
        )
    }
}

/// A database over one text with a `here()` call.
pub fn single(language: Language, source: &str) -> (TestDb, SourceFile) {
    files(&[(language, source)])
}

/// A database over `texts`, and the file of the last one.
pub fn files(texts: &[(Language, &str)]) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    let mut last = None;
    for &(language, text) in texts {
        last = Some(db.add_file_lang(text, language).0);
    }
    db.seal_workspace();
    (db, last.expect("a text"))
}

/// Compile every file of `db` as one compilation with the Kotlin API version
/// `api`, under a compiler of the newest language version.
pub fn set_kotlin_api(db: &mut TestDb, files: &[SourceFile], api: &str) {
    use vlie_salsa::{Compilation, CompilationId, FileCompilations, KotlincOptions};
    let versions = vlie_salsa::LanguageVersions::new(
        db.db(),
        BTreeMap::new(),
        vlie_core::TargetVersions {
            kotlin: vlie_core::KotlinVersion::V2_2,
            ..vlie_core::TargetVersions::default()
        },
    );
    db.db_mut().set_language_versions(versions);
    let id = CompilationId {
        module: "app".into(),
        name: "main".into(),
    };
    let by_file: BTreeMap<_, _> = files
        .iter()
        .map(|sf| (sf.file_id(db.db()), id.clone()))
        .collect();
    let compilation = Compilation {
        kotlinc: Some(Arc::new(KotlincOptions::parse(&[format!(
            "-api-version={api}"
        )]))),
        ..Compilation::default()
    };
    let compilations = FileCompilations::new(
        db.db(),
        by_file,
        std::iter::once((id, compilation)).collect(),
    );
    db.db_mut().set_file_compilations(compilations);
}

/// Ask for `name` at the `here()` of each text in `cases` and compare with
/// what the case expects.
pub fn check(language: Language, ask: Ask, cases: &[(&str, &str, &str, &[&str])]) {
    for &(case, source, name, expected) in cases {
        let (db, sf) = single(language, source);
        assert_eq!(
            Place::here(&db, sf).names(name, ask),
            expected,
            "{case}: `{name}` in {source}"
        );
    }
}

/// A resolved name as text: `local x#1` is the second `x` the body declares,
/// `captured(f) x#0` the first `x` of the enclosing body `f`, `A.B.x` a
/// member of `A.B`, `x()` a method or function, `ext A.x` a member an
/// extension receiver of class `A` gives, `type p.A` a class, `fun f@1:2` the
/// top-level function at item 2 of file 1, and `script x@1:2` a script's
/// property.
pub fn spell<'db>(db: &'db dyn Db, func: FunctionLoc<'db>, name: &ResolvedName<'db>) -> String {
    match name {
        ResolvedName::Local(binding) => format!("local {}", nth_binding(db, func, *binding)),
        ResolvedName::Captured { owner, binding } => {
            let file = db.lookup_file(owner.file(db)).expect("the owner's file");
            let tree = vlie_item_tree::queries::item_tree(db, file);
            let declaring = owner
                .declaration(db, tree)
                .map_or_else(|| "init".into(), |f| f.name.as_str().to_owned());
            format!(
                "captured({declaring}) {}",
                nth_binding(db, *owner, *binding)
            )
        }
        ResolvedName::Type(class) => format!("type {}", class.fqn(db).display()),
        ResolvedName::Member {
            owner,
            member_index,
        } => member(db, func.file(db), *owner, *member_index),
        ResolvedName::Extension {
            receiver,
            member_index,
        } => format!(
            "ext {}",
            member(db, func.file(db), *receiver, *member_index)
        ),
        ResolvedName::TopLevelFn { file, item_index } => {
            format!("fun {}", item(db, *file, *item_index))
        }
        ResolvedName::ScriptProperty { file, item_index } => {
            format!("script {}", item(db, *file, *item_index))
        }
        ResolvedName::Package(_) | ResolvedName::Error => format!("{name:?}"),
    }
}

fn item(db: &dyn Db, file: FileId, index: u32) -> String {
    use vlie_item_tree::Item;
    let source = db.lookup_file(file).expect("the declaring file");
    let name = match &vlie_item_tree::queries::item_tree(db, source).items[index as usize] {
        Item::Function(f) => f.name.as_str(),
        Item::Property(p) => p.name.as_str(),
        _ => panic!("no top-level function or property at {index}"),
    };
    let path = source.path(db);
    let stem = path.rsplit('/').next().unwrap_or(path);
    format!("{name}@{stem}:{index}")
}

fn nth_binding<'db>(db: &'db dyn Db, func: FunctionLoc<'db>, binding: BindingId<'db>) -> String {
    let body = function_body(db, func);
    let name = &body.body.bindings[binding].name;
    let nth = body
        .body
        .bindings
        .iter()
        .filter(|(_, other)| other.name == *name)
        .position(|(id, _)| id == binding)
        .expect("the binding is in its body");
    format!("{name}#{nth}")
}

fn member<'db>(db: &'db dyn Db, from: FileId, owner: TypeId<'db>, index: u32) -> String {
    let class = if matches!(owner.origin(db), DeclOrigin::Anonymous { .. }) {
        "<anonymous>".to_owned()
    } else {
        owner.fqn(db).class_path.join(".")
    };
    if let Some(members) = vlie_hir_queries::local_or_anon_members(db, owner) {
        return match &members[index as usize] {
            MemberItem::Method(m) => format!("{class}.{}()", m.name.as_str()),
            MemberItem::Field(f) => format!("{class}.{}", f.name.as_str()),
            MemberItem::Property(p) => format!("{class}.{}", p.name.as_str()),
            MemberItem::EnumConstant(c) => format!("{class}.{}", c.name.as_str()),
            _ => panic!("a member with no value: {index}"),
        };
    }
    let decl = vlie_declaration_index::type_decl_from(db, from, owner);
    let member = decl.member(db, index).expect("the owner has the member");
    let name = member.name.as_str();
    if matches!(member.kind, MemberDeclKind::Method { .. }) {
        format!("{class}.{name}()")
    } else {
        format!("{class}.{name}")
    }
}
