// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A small workspace in which the alias tests look names up as Kotlin writes
//! them, and the text they compare the answers with.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use vlie_core::KotlinVersion;
use vlie_declaration_index::{
    ClassViewKey, TypeAliasLoc, TypeParameterScope, TypeScope, declared_nested_type_id_in,
    resolve_type_id_from,
};
use vlie_declarations_kotlin::{
    ClassifierLookup, ClassifierScope, ExpandedAliasType, ExpandedTypeArg, class_and_enclosing,
    expanded_alias_decl, lookup_kotlin_classifier, resolve_kotlin_classifier_with_imports,
    type_alias_name,
};
use vlie_item_tree::{Name, TypeRef};
use vlie_salsa::{
    ClasspathInput, Compilation, CompilationId, Db, FileCompilations, FileId, JarEntry,
    KotlincOptions, Language, ModuleAssignments, SourceFile, TestDb, TypeId,
};
use vlie_type_model::Nullability;

// Links the `DeclarationResolver` that supplies supertypes.
use vlie_name_resolution as _;

/// A module of the workspace: its name, its files and what it may see.
#[derive(Clone, Default)]
pub struct Module<'a> {
    pub name: &'a str,
    pub files: &'a [(&'a str, &'a str)],
    pub depends_on: &'a [&'a str],
    pub friends: &'a [&'a str],
    pub friend_of_library: bool,
    pub api: Option<KotlinVersion>,
}

pub struct World {
    pub db: TestDb,
    files: BTreeMap<String, (SourceFile, FileId)>,
}

impl World {
    /// Source files that one compilation reads, with no library.
    pub fn new(files: &[(&str, &str)]) -> Self {
        Self::in_db(TestDb::new(), files)
    }

    /// [`World::new`] over a database of the caller's.
    pub fn in_db(db: TestDb, files: &[(&str, &str)]) -> Self {
        let mut world = Self {
            db,
            files: BTreeMap::new(),
        };
        world.add(files);
        world.db.seal_workspace();
        world
    }

    /// Source files beside the library of `fixtures/alias-library`.
    pub fn with_library(files: &[(&str, &str)]) -> Self {
        let mut db = TestDb::new();
        add_library(&mut db);
        Self::in_db(db, files)
    }

    /// One compilation for each module, beside the library.
    pub fn of_modules(modules: &[Module<'_>]) -> Self {
        let mut db = TestDb::new();
        add_library(&mut db);
        let mut world = Self {
            db,
            files: BTreeMap::new(),
        };
        let id = |name: &str| CompilationId {
            module: name.into(),
            name: "main".into(),
        };
        let mut by_file = BTreeMap::new();
        let mut compilations = BTreeMap::new();
        for module in modules {
            world.add(module.files);
            for (path, _) in module.files {
                by_file.insert(world.file(path), id(module.name));
            }
            let options = KotlincOptions {
                api_version: module.api,
                friend_paths: if module.friend_of_library {
                    vec![library_path()]
                } else {
                    Vec::new()
                },
                ..KotlincOptions::default()
            };
            compilations.insert(
                id(module.name),
                Compilation {
                    archives: Some(Arc::from([library_path()])),
                    depends_on: module.depends_on.iter().map(|name| id(name)).collect(),
                    friend_compilations: module.friends.iter().map(|name| id(name)).collect(),
                    kotlinc: Some(Arc::new(options)),
                    ..Compilation::default()
                },
            );
        }
        world.db.seal_workspace();
        let assigned = by_file
            .iter()
            .map(|(file, id): (&FileId, &CompilationId)| (*file, id.module.clone()))
            .collect();
        let edges = modules
            .iter()
            .map(|module| {
                let depends_on = module.depends_on.iter().map(|&name| name.into()).collect();
                (module.name.into(), depends_on)
            })
            .collect();
        let assignments = ModuleAssignments::new(world.db.db(), assigned, edges);
        world.db.db_mut().set_module_assignments(assignments);
        let table = FileCompilations::builder(by_file, compilations).new(world.db.db());
        world.db.db_mut().set_file_compilations(table);
        world
    }

    fn add(&mut self, files: &[(&str, &str)]) {
        for (path, text) in files {
            let language = if path.ends_with(".java") {
                Language::Java
            } else {
                Language::Kotlin
            };
            let added = self.db.add_file_at(path, text, language);
            self.files.insert((*path).to_owned(), added);
        }
    }

    pub fn edit(&mut self, path: &str, text: &str) {
        let source = self.source(path);
        self.db.set_file_text(source, text);
    }

    pub fn source(&self, path: &str) -> SourceFile {
        self.files[path].0
    }

    pub fn file(&self, path: &str) -> FileId {
        self.files[path].1
    }

    pub fn db(&self) -> &dyn Db {
        self.db.db()
    }

    /// The class `path` (`package:Outer.Inner`) as `file` reads it.
    pub fn class(&self, file: &str, path: &str) -> TypeId<'_> {
        let (package, classes) = path.split_once(':').expect("a package and a class path");
        let from = self.file(file);
        let view = ClassViewKey::of_file(self.db(), from);
        let mut segments = classes.split('.');
        let top = segments.next().expect("a class name");
        let top = resolve_type_id_from(self.db(), from, package, top)
            .unwrap_or_else(|| panic!("no class {package}:{top}"));
        segments.fold(top, |owner, name| {
            declared_nested_type_id_in(self.db(), view, owner, name)
                .unwrap_or_else(|| panic!("no class {name} of {path}"))
        })
    }

    /// The use site in `file`, in the body of the class `around` where one is
    /// given.
    pub fn at(&self, file: &str, around: &str) -> Site<'_> {
        let enclosing = if around.is_empty() {
            Vec::new()
        } else {
            class_and_enclosing(self.db(), self.class(file, around))
        };
        Site {
            world: self,
            file: self.file(file),
            enclosing,
            header: None,
            parameters: Vec::new(),
        }
    }

    /// The use site in the header of the class `class` of `file`.
    pub fn at_header(&self, file: &str, class: &str) -> Site<'_> {
        let class = self.class(file, class);
        let mut enclosing = class_and_enclosing(self.db(), class);
        enclosing.remove(0);
        Site {
            world: self,
            file: self.file(file),
            enclosing,
            header: Some(class),
            parameters: Vec::new(),
        }
    }

    pub fn class_text(&self, class: TypeId<'_>) -> String {
        let fqn = class.fqn(self.db());
        format!("{}:{}", fqn.package, fqn.class_path.join("."))
    }

    /// An alias as `alias package:Owner.Name`.
    pub fn alias_text(&self, from: FileId, alias: TypeAliasLoc<'_>) -> String {
        let view = ClassViewKey::of_file(self.db(), from);
        let name = type_alias_name(self.db(), view, alias).expect("the alias has a name");
        match alias {
            TypeAliasLoc::Source { file, .. } => {
                let source = self.db().lookup_file(file).expect("the declaring file");
                let header = vlie_item_tree::queries::file_header(self.db(), source);
                let package = header.package.as_ref().map(|package| {
                    package
                        .segments()
                        .iter()
                        .map(Name::as_str)
                        .collect::<Vec<_>>()
                        .join(".")
                });
                format!("alias {}:{name}", package.unwrap_or_default())
            }
            TypeAliasLoc::Member { owner, .. } => {
                format!("alias {}.{name}", self.class_text(owner))
            }
            TypeAliasLoc::Library { facade, .. } => {
                format!("library alias {}.{name}", self.class_text(facade))
            }
        }
    }

    /// An expanded type as `package:Outer<args>.Inner<args>`, with the name of a
    /// type parameter and its class as `T@package:Outer`.
    pub fn type_text(&self, ty: &ExpandedAliasType<'_>) -> String {
        let with_nullability = |text: String, nullable: Nullability| match nullable {
            Nullability::NotNull => text,
            Nullability::Nullable => format!("{text}?"),
            Nullability::Unknown => format!("{text}!"),
        };
        match ty {
            ExpandedAliasType::Class {
                type_id,
                args,
                outer,
                nullable,
            } => {
                let mut text = match outer {
                    Some(outer) => {
                        let path = type_id.fqn(self.db());
                        let name = path.class_path.last().expect("a class name");
                        format!("{}.{name}", self.type_text(outer))
                    }
                    None => self.class_text(*type_id),
                };
                if !args.is_empty() {
                    let args: Vec<String> = args.iter().map(|arg| self.arg_text(arg)).collect();
                    text = format!("{text}<{}>", args.join(", "));
                }
                with_nullability(text, *nullable)
            }
            ExpandedAliasType::AliasParam { name, nullable, .. } => {
                with_nullability(name.as_str().to_owned(), *nullable)
            }
            ExpandedAliasType::EnclosingTypeParam {
                owner,
                name,
                nullable,
                ..
            } => with_nullability(format!("{name}@{}", self.class_text(*owner)), *nullable),
            ExpandedAliasType::Function(function) => {
                let list = |types: &[Arc<ExpandedAliasType<'_>>]| {
                    let types: Vec<String> = types.iter().map(|ty| self.type_text(ty)).collect();
                    types.join(", ")
                };
                let suspend = if function.suspend { "suspend " } else { "" };
                let receiver = function
                    .receiver
                    .as_ref()
                    .map_or_else(String::new, |ty| format!("{}.", self.type_text(ty)));
                let params = list(&function.params);
                let ret = self.type_text(&function.ret);
                let text = format!("({suspend}{receiver}({params}) -> {ret})");
                with_nullability(text, function.nullable)
            }
            ExpandedAliasType::Array { element, nullable } => {
                with_nullability(format!("{}[]", self.type_text(element)), *nullable)
            }
            ExpandedAliasType::Primitive(primitive) => format!("{primitive:?}").to_lowercase(),
            ExpandedAliasType::DefinitelyNonNull(ty) => format!("{} & Any", self.type_text(ty)),
            ExpandedAliasType::Error(error) => format!("{error:?}").to_lowercase(),
        }
    }

    fn arg_text(&self, arg: &ExpandedTypeArg<'_>) -> String {
        match arg {
            ExpandedTypeArg::Invariant(ty) => self.type_text(ty),
            ExpandedTypeArg::Covariant(ty) => format!("out {}", self.type_text(ty)),
            ExpandedTypeArg::Contravariant(ty) => format!("in {}", self.type_text(ty)),
            ExpandedTypeArg::Star => "*".to_owned(),
        }
    }

    pub fn text(&self, from: FileId, found: ClassifierLookup<'_>) -> String {
        match found {
            ClassifierLookup::LexicalTypeParam { index } => format!("own parameter {index}"),
            ClassifierLookup::EnclosingTypeParam { owner, index } => {
                format!("parameter {index} of {}", self.class_text(owner))
            }
            ClassifierLookup::Class { type_id, .. } => self.class_text(type_id),
            ClassifierLookup::Alias(alias) => self.alias_text(from, alias),
            ClassifierLookup::Ambiguous => "ambiguous".to_owned(),
            ClassifierLookup::Unresolved => "unresolved".to_owned(),
        }
    }
}

/// A place in a file where a classifier name is written.
#[derive(Clone)]
pub struct Site<'w> {
    pub world: &'w World,
    pub file: FileId,
    pub enclosing: Vec<TypeId<'w>>,
    pub header: Option<TypeId<'w>>,
    pub parameters: Vec<Name>,
}

impl<'w> Site<'w> {
    /// The same place inside a declaration with type parameters of its own.
    pub fn with_parameters(mut self, names: &[&str]) -> Self {
        self.parameters = names.iter().map(|name| Name::new(*name)).collect();
        self
    }

    pub fn type_scope(&self) -> TypeScope<'_, 'w> {
        match self.header {
            Some(owner) => {
                TypeScope::for_header(self.world.db(), self.file, owner, &self.enclosing, &[])
            }
            None => TypeScope::in_classes(self.world.db(), self.file, &self.enclosing),
        }
    }

    pub fn scope(&self) -> ClassifierScope<'_, 'w> {
        ClassifierScope {
            file: self.file,
            enclosing: &self.enclosing,
            type_params: &self.parameters,
            header: self.header,
            type_parameters: self.type_scope().type_parameters,
        }
    }

    /// The accessible classifier that `written` names here.
    pub fn found(&self, written: &str) -> ClassifierLookup<'w> {
        let (qualifier, name) = split_name(written);
        lookup_kotlin_classifier(self.world.db(), self.scope(), &qualifier, &name)
    }

    pub fn lookup(&self, written: &str) -> String {
        self.world.text(self.file, self.found(written))
    }

    /// The classifier that `written` binds here, one without access included.
    pub fn resolve(&self, written: &str) -> String {
        let (qualifier, name) = split_name(written);
        let found = resolve_kotlin_classifier_with_imports(
            self.world.db(),
            self.scope(),
            None,
            &qualifier,
            &name,
        );
        self.world.text(self.file, found)
    }

    /// What the alias that `written` names here stands for.
    pub fn expansion(&self, written: &str) -> String {
        let alias = self
            .found(written)
            .as_alias()
            .unwrap_or_else(|| panic!("`{written}` is no alias"));
        let decl = expanded_alias_decl(self.world.db(), self.file, alias).expect("an expansion");
        self.world.type_text(&decl.body)
    }

    /// Check what each name of `table` denotes here, through
    /// [`lookup_kotlin_classifier`] and, as no case needs a declaration it has
    /// no access to, through [`resolve_kotlin_classifier_with_imports`] alike.
    #[track_caller]
    pub fn assert_names(&self, table: &[(&str, &str)]) {
        for (written, expected) in table {
            assert_eq!(self.lookup(written), *expected, "lookup of `{written}`");
            assert_eq!(self.resolve(written), *expected, "binding of `{written}`");
        }
    }

    /// Check names whose declaration the site has no access to: the lookup
    /// finds nothing, and the binding names the declaration.
    #[track_caller]
    pub fn assert_inaccessible(&self, table: &[(&str, &str)]) {
        for (written, expected) in table {
            assert_eq!(self.lookup(written), "unresolved", "lookup of `{written}`");
            assert_eq!(self.resolve(written), *expected, "binding of `{written}`");
        }
    }
}

pub fn library_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/alias-library.jar")
}

fn add_library(db: &mut TestDb) {
    let jars = Arc::from([JarEntry::new(library_path(), [7; 16])]);
    let classpath = ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(classpath);
}

/// The qualifier and the last name of `a.b.C`.
pub fn split_name(written: &str) -> (Vec<Name>, Name) {
    let mut segments: Vec<Name> = written.split('.').map(Name::new).collect();
    let name = segments.pop().expect("a name");
    (segments, name)
}

/// The type reference `a.b.C<args>`.
pub fn type_ref(written: &str, args: Vec<TypeRef>) -> TypeRef {
    let (qualifier, name) = split_name(written);
    TypeRef::Named {
        qualifier: qualifier.into_boxed_slice(),
        name,
        type_args: args.into_boxed_slice(),
        qualifier_args: Box::default(),
        nullable: Nullability::NotNull,
    }
}

/// The scope of code outside every class of `file`.
pub fn file_scope<'db>(file: FileId) -> ClassifierScope<'static, 'db> {
    ClassifierScope {
        file,
        enclosing: &[],
        type_params: &[],
        header: None,
        type_parameters: TypeParameterScope::Captured,
    }
}
