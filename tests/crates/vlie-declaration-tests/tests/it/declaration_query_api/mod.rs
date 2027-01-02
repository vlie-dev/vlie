// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The declaration queries read through source inputs, small archives and
//! compilation tables that each test sets itself.

mod actuals;
mod archive_copies;
mod callable_edits;
mod canonical;
mod class_loading;
mod compilation_graphs;
mod decl_queries;
mod declaration_resolver;
mod facades;
mod kotlin_internal_annotations;
mod method_owners;
mod nested_types;
mod nullability_candidates;
mod source_callables;
mod source_index;
mod source_nullability;
mod visibility;

use std::collections::BTreeMap;
use std::fmt::Debug;
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use parking_lot::Mutex;
use vlie_salsa::{
    ClasspathInput, Compilation, CompilationId, Db, DeclOrigin, FileCompilations, FileId, FqName,
    JarEntry, TestDb, TypeId, VlieDatabase,
};

const PUBLIC: u16 = 0x0021;
const STATIC: u16 = 0x0008;

/// A class file of the few parts these tests read. Names are internal names,
/// as `p/Outer$Inner`.
#[derive(Clone)]
struct ClassFile<'a> {
    name: &'a str,
    superclass: &'a str,
    interfaces: &'a [&'a str],
    flags: u16,
    major: u16,
    signature: Option<&'a str>,
    /// The `InnerClasses` entries: inner class, outer class, simple name and
    /// flags.
    inner: &'a [(&'a str, &'a str, &'a str, u16)],
    fields: &'a [(u16, &'a str, &'a str)],
    methods: &'a [(u16, &'a str, &'a str)],
}

impl<'a> ClassFile<'a> {
    fn new(name: &'a str) -> Self {
        Self {
            name,
            superclass: "java/lang/Object",
            interfaces: &[],
            flags: PUBLIC,
            major: 52,
            signature: None,
            inner: &[],
            fields: &[],
            methods: &[],
        }
    }

    fn extending(name: &'a str, superclass: &'a str) -> Self {
        Self {
            superclass,
            ..Self::new(name)
        }
    }

    fn bytes(&self) -> Vec<u8> {
        let mut pool = Pool::default();
        let mut body = Vec::new();
        for short in [
            self.flags,
            pool.class(self.name),
            pool.class(self.superclass),
            self.interfaces.len() as u16,
        ] {
            body.extend(short.to_be_bytes());
        }
        for interface in self.interfaces {
            body.extend(pool.class(interface).to_be_bytes());
        }
        for members in [self.fields, self.methods] {
            body.extend((members.len() as u16).to_be_bytes());
            for (flags, name, descriptor) in members {
                for short in [*flags, pool.utf8(name), pool.utf8(descriptor), 0] {
                    body.extend(short.to_be_bytes());
                }
            }
        }
        let attributes = u16::from(self.signature.is_some()) + u16::from(!self.inner.is_empty());
        body.extend(attributes.to_be_bytes());
        if let Some(signature) = self.signature {
            body.extend(pool.utf8("Signature").to_be_bytes());
            body.extend(2u32.to_be_bytes());
            body.extend(pool.utf8(signature).to_be_bytes());
        }
        if !self.inner.is_empty() {
            body.extend(pool.utf8("InnerClasses").to_be_bytes());
            body.extend((2 + 8 * self.inner.len() as u32).to_be_bytes());
            body.extend((self.inner.len() as u16).to_be_bytes());
            for (inner, outer, simple, flags) in self.inner {
                let (inner, outer) = (pool.class(inner), pool.class(outer));
                for short in [inner, outer, pool.utf8(simple), *flags] {
                    body.extend(short.to_be_bytes());
                }
            }
        }
        let mut bytes = vec![0xca, 0xfe, 0xba, 0xbe, 0, 0];
        bytes.extend(self.major.to_be_bytes());
        bytes.extend((pool.entries + 1).to_be_bytes());
        bytes.extend(pool.bytes);
        bytes.extend(body);
        bytes
    }
}

#[derive(Default)]
struct Pool {
    entries: u16,
    bytes: Vec<u8>,
}

impl Pool {
    fn utf8(&mut self, text: &str) -> u16 {
        self.bytes.push(1);
        self.bytes.extend((text.len() as u16).to_be_bytes());
        self.bytes.extend(text.as_bytes());
        self.entries += 1;
        self.entries
    }

    fn class(&mut self, name: &str) -> u16 {
        let name = self.utf8(name);
        self.bytes.push(7);
        self.bytes.extend(name.to_be_bytes());
        self.entries += 1;
        self.entries
    }
}

/// The archives of one test. The index opens an archive by its path, so they
/// are small files in a directory of the test's own.
struct Archives {
    dir: tempfile::TempDir,
    entries: Vec<JarEntry>,
}

impl Archives {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
            entries: Vec::new(),
        }
    }

    /// An archive of `classes`, next on the classpath.
    fn add(&mut self, name: &str, classes: &[ClassFile<'_>]) -> PathBuf {
        let files: Vec<(String, Vec<u8>)> = classes
            .iter()
            .map(|class| (format!("{}.class", class.name), class.bytes()))
            .collect();
        self.add_raw(name, &files)
    }

    fn add_raw(&mut self, name: &str, files: &[(String, Vec<u8>)]) -> PathBuf {
        let entries: Vec<_> = files
            .iter()
            .map(|(name, bytes)| (name.as_str(), bytes.clone()))
            .collect();
        let entry = crate::archive_fixture::jar(self.dir.path(), name, &entries);
        let path = entry.path.clone();
        self.entries.push(entry);
        path
    }

    /// An archive of `classes` that serves as the JDK.
    fn platform(&mut self, name: &str, classes: &[ClassFile<'_>]) -> PathBuf {
        let path = self.add(name, classes);
        self.entries.last_mut().unwrap().jdk_platform = true;
        path
    }

    /// An archive of the library fixtures, next on the classpath.
    fn fixture(&mut self, name: &str) -> PathBuf {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../vlie-binary-library-tests/tests/fixtures")
            .join(name);
        self.entries.push(JarEntry::new(path.clone(), [0; 16]));
        path
    }

    fn install(&self, fixture: &mut TestDb) {
        set_classpath(fixture, &self.entries);
    }
}

fn set_classpath(fixture: &mut TestDb, entries: &[JarEntry]) {
    let input = ClasspathInput::new(fixture.db(), Arc::from(entries));
    fixture.db_mut().set_classpath(input);
}

/// The compilation `name` of the module `app`.
fn id(name: &str) -> CompilationId {
    id_in("app", name)
}

fn id_in(module: &str, name: &str) -> CompilationId {
    CompilationId {
        module: module.into(),
        name: name.into(),
    }
}

/// A compilation reading `archives` and no other one.
fn reading(archives: &[&Path]) -> Compilation {
    Compilation {
        archives: Some(archives.iter().map(|path| path.to_path_buf()).collect()),
        ..Compilation::default()
    }
}

/// A compilation that depends on the compilations `names` of its module.
fn depending(names: &[&str]) -> Compilation {
    Compilation {
        depends_on: names.iter().map(|name| id(name)).collect(),
        ..Compilation::default()
    }
}

/// A source set that refines the source sets `names` of its module.
fn refining(names: &[&str]) -> Compilation {
    Compilation {
        kmp_depends_on: names.iter().map(|name| id(name)).collect(),
        ..Compilation::default()
    }
}

/// Assign `files` to compilations of the module `app`.
fn compile<const N: usize>(
    fixture: &mut TestDb,
    files: &[(FileId, &str)],
    compilations: [(&str, Compilation); N],
) -> FileCompilations {
    let by_file: BTreeMap<FileId, CompilationId> =
        files.iter().map(|(file, name)| (*file, id(name))).collect();
    let compilations: BTreeMap<CompilationId, Compilation> = compilations
        .into_iter()
        .map(|(name, compilation)| (id(name), compilation))
        .collect();
    let table = FileCompilations::new(fixture.db(), by_file, compilations);
    fixture.db_mut().set_file_compilations(table);
    table
}

/// A type with where its declaration comes from: `0:p.C` for the class `p.C`
/// of file 0 and `lib:p.C` for a library class.
fn shown(db: &dyn Db, tid: TypeId<'_>) -> String {
    let name = tid.fqn(db).display();
    match tid.origin(db) {
        DeclOrigin::Source(file) => format!("{}:{name}", file.index()),
        DeclOrigin::Bytecode => format!("lib:{name}"),
        origin => format!("{origin:?}:{name}"),
    }
}

fn shown_all<'db>(db: &'db dyn Db, tids: impl IntoIterator<Item = TypeId<'db>>) -> Vec<String> {
    tids.into_iter().map(|tid| shown(db, tid)).collect()
}

/// The class `path` of `package` that source file `file` declares.
fn source_class<'db>(db: &'db dyn Db, file: FileId, package: &str, path: &[&str]) -> TypeId<'db> {
    TypeId::new(
        db,
        DeclOrigin::Source(file),
        FqName::from_segments(package, path),
    )
}

fn library_class<'db>(db: &'db dyn Db, package: &str, path: &[&str]) -> TypeId<'db> {
    TypeId::new(
        db,
        DeclOrigin::Bytecode,
        FqName::from_segments(package, path),
    )
}

/// The queries a database ran.
#[derive(Clone, Default)]
struct Log(Arc<Mutex<Option<Vec<String>>>>);

impl Log {
    /// A database that reports to the log, and the log itself.
    fn of_new_db() -> (TestDb, Self) {
        let log = Self(Arc::new(Mutex::new(Some(Vec::new()))));
        (TestDb::with_logs(Arc::clone(&log.0)), log)
    }

    /// How often `work` ran the query `name`.
    fn runs(&self, name: &str, work: impl FnOnce()) -> usize {
        self.runs_of([name], work)[0]
    }

    fn runs_of<const N: usize>(&self, names: [&str; N], work: impl FnOnce()) -> [usize; N] {
        *self.0.lock() = Some(Vec::new());
        work();
        let ran = self.0.lock().take().unwrap();
        names.map(|name| {
            let key = format!("database_key: {name}(");
            ran.iter().filter(|event| event.contains(&key)).count()
        })
    }
}

#[derive(Default)]
struct Stop {
    /// The queries to start before the cancellation, when one is due.
    queries: Option<usize>,
    token: Option<salsa::CancellationToken>,
}

/// Cancel `read` at each query it starts in turn, each time in a database of
/// its own, and read again. The second read must give what an undisturbed
/// database gives, so a cancelled read leaves no half-made answer behind.
/// Returns how many queries the read starts.
fn cancel_at_each_query<T: PartialEq + Debug>(
    prepare: impl Fn(&mut TestDb),
    read: impl Fn(&VlieDatabase) -> T,
) -> usize {
    let mut undisturbed = TestDb::new();
    prepare(&mut undisturbed);
    let expected = read(undisturbed.db());
    let mut cancelled = 0;
    for started in 0.. {
        let stop = Arc::new(Mutex::new(Stop::default()));
        let hook = Arc::clone(&stop);
        let mut fixture = TestDb::with_event_hook(move |event| {
            if !matches!(event.kind, salsa::EventKind::WillExecute { .. }) {
                return;
            }
            let mut stop = hook.lock();
            match &mut stop.queries {
                Some(0) => {
                    stop.queries = None;
                    stop.token.as_ref().unwrap().cancel();
                }
                Some(left) => *left -= 1,
                None => {}
            }
        });
        prepare(&mut fixture);
        *stop.lock() = Stop {
            queries: Some(started),
            token: Some(salsa::Database::cancellation_token(fixture.db())),
        };
        let first = salsa::Cancelled::catch(AssertUnwindSafe(|| read(fixture.db())));
        if stop.lock().queries.is_some() {
            assert_eq!(first.expect("undisturbed read"), expected);
            assert!(
                cancelled > 0,
                "at least one cancellation must reach the caller"
            );
            return started;
        }
        match first {
            Err(cause) => {
                assert!(matches!(cause, salsa::Cancelled::Local), "{cause:?}");
                cancelled += 1;
            }
            Ok(value) => assert_eq!(
                value, expected,
                "completed despite cancellation at {started}"
            ),
        }
        assert_eq!(read(fixture.db()), expected, "after query {started}");
    }
    unreachable!()
}
