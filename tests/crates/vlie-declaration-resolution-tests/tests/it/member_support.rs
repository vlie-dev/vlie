// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the tests of member closures, access and Kotlin scopes share: a small
//! workspace, class files built in memory, and members shown as text.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::Arc;

use vlie_declaration_resolution::ResolvedName;
use vlie_declaration_types::{ItemLoc, MemberDeclKind};
use vlie_hir_queries::FunctionLoc;
use vlie_item_tree::{MemberItem, ParamItem, TypeRef};
use vlie_salsa::{
    ClasspathInput, Compilation, CompilationId, Db, DeclOrigin, FileCompilations, FileId, JarEntry,
    KotlincOptions, Language, SourceFile, TestDb, TypeId,
};

/// A workspace of small sources, each known by its position.
pub struct Sources {
    pub db: TestDb,
    pub files: Vec<SourceFile>,
    /// Keeps the archives of the classpath on disk.
    _archives: Option<tempfile::TempDir>,
}

/// A Java source.
pub fn java(text: &str) -> (Language, &str) {
    (Language::Java, text)
}

/// A Kotlin source.
pub fn kotlin(text: &str) -> (Language, &str) {
    (Language::Kotlin, text)
}

impl Sources {
    pub fn new(sources: &[(Language, &str)]) -> Self {
        Self::in_db(TestDb::new(), sources)
    }

    /// `sources` in `db`, which a test made to watch its queries.
    pub fn in_db(mut db: TestDb, sources: &[(Language, &str)]) -> Self {
        let files = sources
            .iter()
            .map(|(language, text)| db.add_file_lang(text, *language).0)
            .collect();
        db.seal_workspace();
        Self {
            db,
            files,
            _archives: None,
        }
    }

    /// `sources` over an archive of the class files `classes`.
    pub fn over_classes(classes: &[ClassFile], sources: &[(Language, &str)]) -> Self {
        let dir = tempfile::tempdir().expect("a directory for the archive");
        let path = dir.path().join("lib.jar");
        let mut jar = zip::ZipWriter::new(std::fs::File::create(&path).expect("a new archive"));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for class in classes {
            jar.start_file(format!("{}.class", class.name), options)
                .expect("a new entry");
            jar.write_all(&class.bytes()).expect("written bytes");
        }
        jar.finish().expect("a finished archive");
        let mut fixture = Self::over_archives(&[path], sources);
        fixture._archives = Some(dir);
        fixture
    }

    /// `sources` over archives that exist.
    pub fn over_archives(archives: &[PathBuf], sources: &[(Language, &str)]) -> Self {
        let mut db = TestDb::new();
        let entries: Vec<JarEntry> = archives
            .iter()
            .map(|path| {
                let hash = *vlie_runtime::hash_archive(path)
                    .expect("a readable archive")
                    .as_bytes();
                JarEntry::new(path.clone(), hash)
            })
            .collect();
        let classpath = ClasspathInput::new(db.db(), Arc::from(entries));
        db.db_mut().set_classpath(classpath);
        Self::in_db(db, sources)
    }

    pub fn db(&self) -> &dyn Db {
        self.db.db()
    }

    pub fn file(&self, index: usize) -> FileId {
        self.files[index].file_id(self.db.db())
    }

    /// Compile source `n` by the compilation `of[n]`, and describe each
    /// compilation with `compilations`.
    pub fn compile(&mut self, of: &[&str], compilations: &[(&str, Compilation)]) {
        let by_file = of
            .iter()
            .enumerate()
            .map(|(index, name)| (self.file(index), compilation_id(name)))
            .collect();
        let compilations: BTreeMap<_, _> = compilations
            .iter()
            .map(|(name, compilation)| (compilation_id(name), compilation.clone()))
            .collect();
        let input = FileCompilations::new(self.db.db(), by_file, compilations);
        self.db.db_mut().set_file_compilations(input);
    }

    /// Compile every source with `-api-version=<version>`.
    pub fn at_api_version(&mut self, version: &str) {
        let of = vec!["main"; self.files.len()];
        let options = KotlincOptions::parse(&[format!("-api-version={version}")]);
        self.compile(
            &of,
            &[(
                "main",
                Compilation {
                    kotlinc: Some(Arc::new(options)),
                    ..Compilation::default()
                },
            )],
        );
    }

    /// The class `path` names, its package before a `/`: `p/Outer.Inner`.
    pub fn class(&self, path: &str) -> TypeId<'_> {
        let (package, names) = path.rsplit_once('/').unwrap_or(("", path));
        let mut names = names.split('.');
        let first = names.next().expect("a class name");
        let top = vlie_declaration_index::resolve_type_id(self.db(), package, first)
            .unwrap_or_else(|| panic!("no class {path}"));
        names.fold(top, |outer, name| {
            vlie_declaration_index::declared_nested_type_id(self.db(), outer, name)
                .unwrap_or_else(|| panic!("no class {name} in {path}"))
        })
    }

    /// The body of member `member` of the class at the top of source `file`.
    pub fn body(&self, file: usize, top_level: u32, member: u32) -> FunctionLoc<'_> {
        FunctionLoc::of_member(
            self.db(),
            self.file(file),
            ItemLoc::top_level(top_level),
            member,
        )
    }

    /// The local class `index` in the body of `func`.
    pub fn local<'a>(&'a self, func: FunctionLoc<'a>, index: u32) -> TypeId<'a> {
        let body = vlie_hir_queries::function_body(self.db(), func);
        vlie_hir_queries::local_class_type_id(self.db(), &body.body, func, index)
            .expect("a local class")
    }

    /// The anonymous class `index` in the body of `func`.
    pub fn anonymous<'a>(&'a self, func: FunctionLoc<'a>, index: u32) -> TypeId<'a> {
        vlie_hir_queries::anonymous_class_type_id(self.db(), func, index)
    }

    /// `names` as text, each with the class that declares it: `Base.f(int)`.
    pub fn show<'a>(&self, names: impl IntoIterator<Item = ResolvedName<'a>>) -> Vec<String> {
        names
            .into_iter()
            .map(|name| show(self.db(), name))
            .collect()
    }

    /// [`Sources::show`] in alphabetical order, for answers whose order
    /// carries no meaning.
    pub fn show_sorted<'a>(
        &self,
        names: impl IntoIterator<Item = ResolvedName<'a>>,
    ) -> Vec<String> {
        let mut shown = self.show(names);
        shown.sort();
        shown
    }
}

pub fn compilation_id(name: &str) -> CompilationId {
    CompilationId {
        module: "app".into(),
        name: name.into(),
    }
}

/// An archive the binary library tests keep.
pub fn library_fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../vlie-binary-library-tests/tests/fixtures")
        .join(name)
}

/// An archive of this crate's tests.
pub fn own_fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn show(db: &dyn Db, name: ResolvedName<'_>) -> String {
    match name {
        ResolvedName::Member {
            owner,
            member_index,
        } => show_member(db, owner, member_index),
        ResolvedName::Extension {
            receiver,
            member_index,
        } => format!("receiver {}", show_member(db, receiver, member_index)),
        ResolvedName::Type(class) => format!("class {}", class_name(db, class)),
        ResolvedName::TopLevelFn { file, item_index } => {
            let source = db.lookup_file(file).expect("a source");
            match vlie_item_tree::queries::item_tree(db, source)
                .items
                .get(item_index as usize)
            {
                Some(vlie_item_tree::Item::Function(function)) => format!(
                    "fun {}#{}{}",
                    function.name.as_str(),
                    file.index(),
                    show_params(&function.params)
                ),
                other => panic!("no function at {item_index}: {other:?}"),
            }
        }
        ResolvedName::ScriptProperty { item_index, .. } => format!("script property {item_index}"),
        other => format!("{other:?}"),
    }
}

/// The qualified name of `class`, its package before a `/` when it has one.
pub fn class_name(db: &dyn Db, class: TypeId<'_>) -> String {
    let fqn = class.fqn(db);
    let path = fqn
        .class_path
        .iter()
        .map(|segment| segment.as_str())
        .collect::<Vec<_>>()
        .join(".");
    let path = match class.origin(db) {
        DeclOrigin::Anonymous { .. } => "anonymous".to_owned(),
        _ => path,
    };
    if fqn.package.is_empty() {
        path
    } else {
        format!("{}/{path}", fqn.package)
    }
}

fn show_member(db: &dyn Db, owner: TypeId<'_>, index: u32) -> String {
    let class = class_name(db, owner);
    if let Some(members) = vlie_hir_queries::local_or_anon_members(db, owner) {
        return match members.get(index as usize).expect("a member") {
            MemberItem::Method(method) => format!(
                "{class}.{}{}{}",
                show_receiver(method.receiver_type.as_ref()),
                method.name.as_str(),
                show_params(&method.params)
            ),
            MemberItem::Property(property) => format!(
                "{class}.{}{}",
                show_receiver(property.receiver_type.as_ref()),
                property.name.as_str()
            ),
            MemberItem::Field(field) => format!("{class}.{}", field.name.as_str()),
            MemberItem::EnumConstant(constant) => format!("{class}.{}", constant.name.as_str()),
            other => panic!("no member of a closure: {other:?}"),
        };
    }
    let decl = vlie_declaration_index::type_decl(db, owner);
    let member = decl.member(db, index).expect("a member");
    let name = member.name.as_str();
    if let DeclOrigin::Source(file) = owner.origin(db) {
        let source = db.lookup_file(file).expect("a source");
        let tree = vlie_item_tree::queries::item_tree(db, source);
        let item = vlie_declaration_index::class_item_for_fqn(tree, &owner.fqn(db))
            .and_then(|item| item.members.get(index as usize));
        return match item {
            Some(MemberItem::Method(method)) => format!(
                "{class}.{}{name}{}",
                show_receiver(method.receiver_type.as_ref()),
                show_params(&method.params)
            ),
            Some(MemberItem::Property(property)) => format!(
                "{class}.{}{name}",
                show_receiver(property.receiver_type.as_ref())
            ),
            Some(MemberItem::Constructor(constructor)) => {
                format!("{class}.<init>{}", show_params(&constructor.params))
            }
            _ => format!("{class}.{name}"),
        };
    }
    let receiver = decl.kotlin_receiver_type(index);
    let shown = show_receiver(receiver.as_ref());
    match member.kind {
        MemberDeclKind::Method { .. } | MemberDeclKind::Constructor { .. } => {
            let types = decl.member_param_type_refs(db, index);
            let params: Vec<String> = types
                .iter()
                .skip(usize::from(receiver.is_some()))
                .map(show_type)
                .collect();
            format!("{class}.{shown}{name}({})", params.join(", "))
        }
        _ => format!("{class}.{shown}{name}"),
    }
}

fn show_receiver(receiver: Option<&TypeRef>) -> String {
    receiver.map_or_else(String::new, |receiver| format!("{}.", show_type(receiver)))
}

fn show_params(params: &[ParamItem]) -> String {
    let params: Vec<String> = params
        .iter()
        .map(|param| show_type(&param.type_ref))
        .collect();
    format!("({})", params.join(", "))
}

/// A type by its simple names, without its type arguments.
fn show_type(ty: &TypeRef) -> String {
    match ty.unannotated() {
        TypeRef::Named { name, .. } | TypeRef::TypeVariable { name, .. } => {
            name.as_str().to_owned()
        }
        TypeRef::Primitive(primitive) => format!("{primitive:?}").to_lowercase(),
        TypeRef::Array { element, .. } => format!("{}[]", show_type(element)),
        TypeRef::DefinitelyNonNull(inner) => format!("{} & Any", show_type(inner)),
        TypeRef::Function { params, .. } => {
            let params: Vec<String> = params.iter().map(show_type).collect();
            format!("({}) ->", params.join(", "))
        }
        other => format!("{other:?}"),
    }
}

/// A class file to write, with names in the JVM's own form.
#[derive(Clone, Debug, Default)]
pub struct ClassFile {
    pub name: &'static str,
    pub access: u16,
    pub superclass: Option<&'static str>,
    pub interfaces: &'static [&'static str],
    pub signature: Option<&'static str>,
    /// The access, name and descriptor of each field.
    pub fields: &'static [(u16, &'static str, &'static str)],
    /// The access, name, descriptor and generic signature of each method.
    pub methods: &'static [(u16, &'static str, &'static str, Option<&'static str>)],
    /// The `InnerClasses` entries: the class, its outer class, its simple name
    /// and its access.
    pub inner: &'static [(&'static str, &'static str, &'static str, u16)],
}

pub const ACC_PUBLIC: u16 = 0x0001;
pub const ACC_PRIVATE: u16 = 0x0002;
pub const ACC_PROTECTED: u16 = 0x0004;
pub const ACC_STATIC: u16 = 0x0008;
pub const ACC_ABSTRACT: u16 = 0x0400;
pub const ACC_INTERFACE: u16 = 0x0200;

#[derive(Default)]
struct Pool {
    bytes: Vec<u8>,
    count: u16,
}

impl Pool {
    fn utf8(&mut self, text: &str) -> u16 {
        self.bytes.push(1);
        self.bytes.extend(
            u16::try_from(text.len())
                .expect("a short name")
                .to_be_bytes(),
        );
        self.bytes.extend(text.as_bytes());
        self.count += 1;
        self.count
    }

    fn class(&mut self, name: &str) -> u16 {
        let name = self.utf8(name);
        self.bytes.push(7);
        self.bytes.extend(name.to_be_bytes());
        self.count += 1;
        self.count
    }
}

impl ClassFile {
    /// The class file (JVMS 4.1), as Java 8 writes it.
    fn bytes(&self) -> Vec<u8> {
        let mut pool = Pool::default();
        let signature_name = pool.utf8("Signature");
        let signature = |pool: &mut Pool, out: &mut Vec<u8>, text: Option<&str>| match text {
            Some(text) => {
                let value = pool.utf8(text);
                out.extend([0, 1]);
                out.extend(signature_name.to_be_bytes());
                out.extend([0, 0, 0, 2]);
                out.extend(value.to_be_bytes());
            }
            None => out.extend([0, 0]),
        };
        let mut body = Vec::new();
        body.extend(self.access.to_be_bytes());
        body.extend(pool.class(self.name).to_be_bytes());
        let superclass = pool.class(self.superclass.unwrap_or("java/lang/Object"));
        body.extend(superclass.to_be_bytes());
        body.extend((self.interfaces.len() as u16).to_be_bytes());
        for interface in self.interfaces {
            body.extend(pool.class(interface).to_be_bytes());
        }
        body.extend((self.fields.len() as u16).to_be_bytes());
        for (access, name, descriptor) in self.fields {
            body.extend(access.to_be_bytes());
            body.extend(pool.utf8(name).to_be_bytes());
            body.extend(pool.utf8(descriptor).to_be_bytes());
            body.extend([0, 0]);
        }
        body.extend((self.methods.len() as u16).to_be_bytes());
        for (access, name, descriptor, generic) in self.methods {
            body.extend(access.to_be_bytes());
            body.extend(pool.utf8(name).to_be_bytes());
            body.extend(pool.utf8(descriptor).to_be_bytes());
            signature(&mut pool, &mut body, *generic);
        }
        let mut attributes = Vec::new();
        signature(&mut pool, &mut attributes, self.signature);
        if !self.inner.is_empty() {
            attributes[1] += 1;
            attributes.extend(pool.utf8("InnerClasses").to_be_bytes());
            attributes.extend((self.inner.len() as u32 * 8 + 2).to_be_bytes());
            attributes.extend((self.inner.len() as u16).to_be_bytes());
            for (class, outer, name, access) in self.inner {
                attributes.extend(pool.class(class).to_be_bytes());
                attributes.extend(pool.class(outer).to_be_bytes());
                attributes.extend(pool.utf8(name).to_be_bytes());
                attributes.extend(access.to_be_bytes());
            }
        }
        body.extend(attributes);
        let mut out = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 52];
        out.extend((pool.count + 1).to_be_bytes());
        out.extend(pool.bytes);
        out.extend(body);
        out
    }
}
