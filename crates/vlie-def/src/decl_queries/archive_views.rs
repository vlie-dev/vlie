// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Archive ordering and view keys for declaration reads and shared walks.

use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_salsa::{Db, FileId};

use super::ClassCopy;

/// The archive search order for a compilation or a shared supertype walk
/// (REQ-7912). A shared walk restricts only the archives in its selection.
///
/// javac's `ClassFinder` searches the platform classes, then the class
/// path in order, and takes the first copy. A compilation therefore reads
/// its own platform's copy first and never another compilation's platform,
/// then the archives its classpath lists, in that order, and no other
/// archive, as `main` reads no `test`-scoped jar (ADR-0437) and no archive
/// only another module's build brings (ADR-0702). A compilation whose project
/// model records no classpath has no list to follow, and reads every other
/// archive of the pool next, in the pool's order.
#[derive(Default, Debug, PartialEq, Eq, Hash)]
pub struct ClassView {
    /// One slot per pool archive. Explicit ranks precede unlisted archives,
    /// which keep pool order. Hidden archives never participate in a lookup.
    ranks: Box<[u32]>,
}

impl ClassView {
    /// The highest visible rank puts pool-order ties after every explicit
    /// choice. A lower value would leave fewer ranks for long classpaths.
    const UNRANKED: u32 = u32::MAX - 1;
    /// Reserve the last slot so exclusion cannot collide with a visible
    /// rank. This costs one rank and avoids a separate visibility bitmap.
    const HIDDEN: u32 = u32::MAX;

    /// The copy this view reads among `copies`, given in the pool's order,
    /// or `None` when it hides every one.
    pub fn pick<'a>(&self, copies: impl Iterator<Item = &'a ClassCopy>) -> Option<&'a ClassCopy> {
        copies
            .filter(|copy| !self.hides(copy.jar_index))
            .min_by_key(|copy| (self.search_rank(copy.jar_index), copy.jar_index))
    }

    /// Whether this view never reads the archive at `jar_index`.
    pub fn hides(&self, jar_index: u32) -> bool {
        self.search_rank(jar_index) == Self::HIDDEN
    }

    /// Where this view searches the archive at `jar_index`: its rank when
    /// it reads it before the unlisted ones, and after every ranked archive
    /// otherwise, the unlisted ones among themselves in the pool's order.
    fn search_rank(&self, jar_index: u32) -> u32 {
        self.ranks
            .get(jar_index as usize)
            .copied()
            .unwrap_or(Self::UNRANKED)
    }
}

/// The classpath positions of the archives `key` reads, in the order it
/// searches them, as [`ClassView::pick`] ranks copies: the archives its
/// `--patch-module` names, its platform, then
/// its classpath's order, then the rest of the pool in the pool's order,
/// leaving out the archives it hides. The pool's order for
/// [`ClassViewKey::POOL`].
pub fn archives_in(db: &dyn Db, key: ClassViewKey<'_>) -> Vec<u32> {
    let Some(classpath) = db.classpath() else {
        return Vec::new();
    };
    let count = classpath.jars(db).len() as u32;
    let mut order: Vec<u32> = (0..count).collect();
    if let Some(view) = class_view(db, key) {
        order.retain(|index| !view.hides(*index));
        order.sort_by_key(|&index| (view.search_rank(index), index));
    }
    order
}

/// The copy of the class with binary name `binary_name`, `p.Outer$Inner`,
/// that `key` reads, or `None` when no archive it reads holds one.
pub fn class_copy_named(
    db: &dyn Db,
    key: ClassViewKey<'_>,
    binary_name: &str,
) -> Option<ClassCopy> {
    let classpath = db.classpath()?;
    let index = vlie_stubs::classpath_class_index(db, classpath);
    match class_view(db, key) {
        Some(view) => view.pick(index.copies(binary_name)).cloned(),
        None => index.location(binary_name).cloned(),
    }
}

/// Every compilation's [`ClassView`], memoized per revision of the two inputs
/// it reads.
#[derive(Default, PartialEq, Eq, salsa::SalsaValue)]
pub(crate) struct ClassViews {
    by_compilation: FxHashMap<vlie_salsa::CompilationId, Arc<ClassView>>,
    kotlin_by_compilation: FxHashMap<vlie_salsa::CompilationId, Arc<ClassView>>,
}

impl ClassViews {
    /// Every compilation's class view in this workspace.
    pub(crate) fn views(&self) -> impl Iterator<Item = &Arc<ClassView>> {
        self.by_compilation
            .values()
            .chain(self.kotlin_by_compilation.values())
    }
}

/// Every compilation's class view (ADR-0571).
#[salsa::tracked(returns(clone))]
pub(crate) fn class_views(
    db: &dyn Db,
    compilations: vlie_salsa::FileCompilations,
    classpath: vlie_salsa::ClasspathInput,
) -> Arc<ClassViews> {
    // ct.sym and multi-release dependencies can share a path across views,
    // and a composite metadata archive's source sets share one path.
    type PoolKey<'a> = (&'a std::path::Path, Option<u16>, Option<&'a str>);
    let index: FxHashMap<PoolKey<'_>, u32> = classpath
        .jars(db)
        .iter()
        .enumerate()
        .map(|(i, jar)| {
            (
                (jar.path.as_path(), jar.release, jar.source_set.as_deref()),
                i as u32,
            )
        })
        .collect();
    let platform_index = |platform: Option<&vlie_salsa::PlatformArchive>| {
        let platform = platform?;
        index
            .get(&(platform.path.as_path(), platform.release, None))
            .copied()
    };
    let table = compilations.compilations(db);
    let releases = compilations.jar_releases(db);
    let lookup = |path: &std::path::Path, release: Option<u16>| {
        index
            .get(&(path, release, None))
            .or_else(|| index.get(&(path, None, None)))
            .copied()
    };
    // A composite metadata archive contributes the source sets the
    // compilation sees, most specific first, so an `actual` it sees ranks
    // before its `expect`.
    let positions = |id: &vlie_salsa::CompilationId,
                     compilation: &vlie_salsa::Compilation,
                     archives: &[std::path::PathBuf]|
     -> Vec<u32> {
        let release = releases.get(id).copied();
        let mut positions = Vec::with_capacity(archives.len());
        for path in archives {
            match compilation.kmp_source_sets.get(path) {
                Some(source_sets) => positions.extend(source_sets.iter().filter_map(|set| {
                    index
                        .get(&(path.as_path(), None, Some(set.as_str())))
                        .copied()
                })),
                None => positions.extend(lookup(path, release)),
            }
        }
        positions
    };
    let pool_len = classpath.jars(db).len();
    // Every platform some compilation compiles against: a compilation reads
    // its own alone, as javac and kotlinc each read one JDK's classes (REQ-9985).
    let platforms: FxHashSet<u32> = table
        .values()
        .flat_map(|compilation| {
            [
                platform_index(compilation.platform.as_ref()),
                platform_index(compilation.kotlin_platform.as_ref()),
            ]
        })
        .flatten()
        .collect();
    // Every archive some compilation's `--patch-module` names, which javac
    // reads before the platform for that compilation alone (ADR-0645).
    let patch_positions = |id: &vlie_salsa::CompilationId,
                           compilation: &vlie_salsa::Compilation| {
        compilation
            .patches
            .iter()
            .filter_map(|patch| lookup(patch.path.as_path(), releases.get(id).copied()))
            .collect::<Vec<_>>()
    };
    let patches: FxHashSet<u32> = table
        .iter()
        .flat_map(|(id, compilation)| patch_positions(id, compilation))
        .collect();
    let mut shared: FxHashSet<Arc<ClassView>> = FxHashSet::default();
    let mut build_view = |id: &vlie_salsa::CompilationId,
                          compilation: &vlie_salsa::Compilation,
                          platform: Option<u32>| {
        let mut ranks = vec![ClassView::UNRANKED; pool_len].into_boxed_slice();
        let mut next = 0;
        let own_patches = patch_positions(id, compilation);
        for &patch in &own_patches {
            let slot = &mut ranks[patch as usize];
            if *slot == ClassView::UNRANKED {
                *slot = next;
                next += 1;
            }
        }
        for &patch in &patches {
            if ranks[patch as usize] == ClassView::UNRANKED {
                ranks[patch as usize] = ClassView::HIDDEN;
            }
        }
        if let Some(own) = platform {
            for &index in &platforms {
                let slot = &mut ranks[index as usize];
                if index != own {
                    *slot = ClassView::HIDDEN;
                } else if *slot == ClassView::UNRANKED {
                    *slot = next;
                    next += 1;
                }
            }
        }
        if let Some(archives) = compilation.archives.as_deref() {
            for archive in positions(id, compilation, archives) {
                let slot = &mut ranks[archive as usize];
                if *slot == ClassView::UNRANKED {
                    *slot = next;
                    next += 1;
                }
            }
            // A recorded classpath hides unlisted libraries. A build
            // without an explicit platform still reads the default JDK.
            for (i, slot) in ranks.iter_mut().enumerate() {
                if *slot == ClassView::UNRANKED && !platforms.contains(&(i as u32)) {
                    *slot = ClassView::HIDDEN;
                }
            }
        }
        if !compilation.target_platform.uses_jvm() {
            for (rank, jar) in ranks.iter_mut().zip(classpath.jars(db).iter()) {
                if jar.jdk_platform {
                    *rank = ClassView::HIDDEN;
                }
            }
        }
        let view = ClassView { ranks };
        shared.get(&view).cloned().unwrap_or_else(|| {
            let view = Arc::new(view);
            shared.insert(Arc::clone(&view));
            view
        })
    };
    let mut by_compilation = FxHashMap::default();
    let mut kotlin_by_compilation = FxHashMap::default();
    for (id, compilation) in table {
        let java_platform = platform_index(compilation.platform.as_ref());
        by_compilation.insert(id.clone(), build_view(id, compilation, java_platform));
        if compilation.kotlin_platform.is_some()
            && compilation.kotlin_platform != compilation.platform
        {
            let kotlin_platform = platform_index(compilation.kotlin_platform.as_ref());
            kotlin_by_compilation.insert(id.clone(), build_view(id, compilation, kotlin_platform));
        }
    }
    Arc::new(ClassViews {
        by_compilation,
        kotlin_by_compilation,
    })
}

/// A compilation, interned so its view can be a query of its own.
#[salsa::interned(debug)]
struct CompilationKey {
    #[returns(ref)]
    id: vlie_salsa::CompilationId,
}

/// One compilation's class view, a query of its own so that a change to
/// another compilation's classpath backdates here and re-runs no analysis
/// of this compilation's files.
#[salsa::tracked(returns(clone))]
fn compilation_class_view<'db>(
    db: &'db dyn Db,
    compilations: vlie_salsa::FileCompilations,
    classpath: vlie_salsa::ClasspathInput,
    key: CompilationKey<'db>,
    kotlin: bool,
) -> Option<Arc<ClassView>> {
    let views = class_views(db, compilations, classpath);
    let id = key.id(db);
    if kotlin {
        views
            .kotlin_by_compilation
            .get(id)
            .or_else(|| views.by_compilation.get(id))
            .cloned()
    } else {
        views.by_compilation.get(id).cloned()
    }
}

/// Which declaration view a source reader takes (ADR-0679).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, salsa::SalsaValue)]
pub enum SourceView {
    /// Each source file as its own language declares it, as Kotlin reads
    /// Kotlin.
    Declared,
    /// Kotlin source through its JVM projection (ADR-0417), and library
    /// bytecode without Kotlin-only members, as Java reads it.
    Jvm,
}

/// The library copies a read can distinguish. A shared walk carries no
/// compilation, so unrelated entries on a reader's classpath cannot affect it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, salsa::SalsaValue)]
enum LibraryView<'db> {
    Pool,
    Copies(ArchiveSelection<'db>),
    Compilation(CompilationKey<'db>),
    KotlinCompilation(CompilationKey<'db>),
}

/// Which compilation and JDK platform a declaration's view reads.
///
/// Declarations carry this value instead of a bare `CompilationId` so a
/// declaration read by a Kotlin file keeps the compilation's Kotlin platform
/// when it resolves supertypes, bounds, or nested classes.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CompilationView {
    /// The compilation whose classpath and visibility apply.
    pub id: vlie_salsa::CompilationId,
    /// Whether this view reads the compilation's Kotlin platform.
    pub kotlin: bool,
}

/// The library copies and Kotlin source declarations a read takes.
///
/// An analysis carries the key of the file it analyzes into every read of a
/// class's shape, its kind, type parameters, supertypes and members, and a
/// memoized query that reads one takes the key as an argument, so it
/// depends on that reader's view alone.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, salsa::SalsaValue)]
pub struct ClassViewKey<'db> {
    library: LibraryView<'db>,
    source: SourceView,
    /// The reader is Kotlin, which resolves a member class by its class file
    /// alone. Every other reader also sees one that the enclosing class file
    /// declares and no class file supplies, as javac does. A file's declared
    /// view equals the view of its compilation for its language, which the
    /// override walk compares.
    kotlin: bool,
}

impl<'db> ClassViewKey<'db> {
    /// The pool's first copy of every class, with each source file as its
    /// language declares it.
    pub const POOL: Self = ClassViewKey {
        library: LibraryView::Pool,
        source: SourceView::Declared,
        kotlin: false,
    };

    /// Prefer the named archive's copy, with the rest of the pool available
    /// for declarations that archive does not hold.
    pub fn of_archive(db: &'db dyn Db, archive: u32) -> Option<Self> {
        db.classpath()?.jars(db).get(archive as usize)?;
        let scope = ArchiveSet::new(db, &[archive][..]);
        Some(Self {
            library: LibraryView::Copies(ArchiveSelection::new(db, scope, &[archive][..])),
            source: SourceView::Declared,
            kotlin: false,
        })
    }

    /// The key of the compilation `id`, with each source file as its
    /// language declares it.
    pub fn of_compilation(db: &'db dyn Db, id: vlie_salsa::CompilationId) -> Self {
        ClassViewKey {
            library: LibraryView::Compilation(CompilationKey::new(db, id)),
            source: SourceView::Declared,
            kotlin: false,
        }
    }

    /// The key of the compilation `id` reading its Kotlin platform, with each
    /// source file as its language declares it.
    pub fn of_kotlin_compilation(db: &'db dyn Db, id: vlie_salsa::CompilationId) -> Self {
        ClassViewKey {
            library: LibraryView::KotlinCompilation(CompilationKey::new(db, id)),
            source: SourceView::Declared,
            kotlin: true,
        }
    }

    /// Rebuilds a [`ClassViewKey`] from a stored [`CompilationView`].
    pub fn of_compilation_view(db: &'db dyn Db, view: CompilationView) -> Self {
        let key = CompilationKey::new(db, view.id);
        let library = if view.kotlin {
            LibraryView::KotlinCompilation(key)
        } else {
            LibraryView::Compilation(key)
        };
        ClassViewKey {
            library,
            source: SourceView::Declared,
            kotlin: view.kotlin,
        }
    }

    /// The key a read from `from` takes: its compilation's, else its
    /// module's `main` where that stands for it, else the pool's (see
    /// `compilation_of_file`, which `visible_types` shares), and the JVM
    /// view of Kotlin source when `from` is a Java file.
    pub fn of_file(db: &'db dyn Db, from: FileId) -> Self {
        let compilation =
            crate::canonical::compilation_of_file(db, from).map(|id| CompilationKey::new(db, id));
        let language = db.lookup_file(from).map(|file| file.language(db));
        let source = match language {
            Some(vlie_salsa::Language::Java) => SourceView::Jvm,
            _ => SourceView::Declared,
        };
        let kotlin = matches!(
            language,
            Some(vlie_salsa::Language::Kotlin | vlie_salsa::Language::KotlinScript)
        );
        let library = match compilation {
            Some(key) if kotlin => LibraryView::KotlinCompilation(key),
            Some(key) => LibraryView::Compilation(key),
            None => LibraryView::Pool,
        };
        // In a workspace with compilations, a file in none of them reads the
        // pool as every other such file does.
        let kotlin = kotlin && (compilation.is_some() || db.file_compilations().is_none());
        ClassViewKey {
            library,
            source,
            kotlin,
        }
    }

    /// The reader's compilation, or `None` for pooled and copy-only walks.
    pub fn compilation(self, db: &'db dyn Db) -> Option<&'db vlie_salsa::CompilationId> {
        match self.library {
            LibraryView::Compilation(key) | LibraryView::KotlinCompilation(key) => Some(key.id(db)),
            LibraryView::Pool | LibraryView::Copies(_) => None,
        }
    }

    /// The reader's compilation and platform selection, or `None` for pooled
    /// and copy-only walks.
    pub fn compilation_view(self, db: &'db dyn Db) -> Option<CompilationView> {
        match self.library {
            LibraryView::Compilation(key) => Some(CompilationView {
                id: key.id(db).clone(),
                kotlin: false,
            }),
            LibraryView::KotlinCompilation(key) => Some(CompilationView {
                id: key.id(db).clone(),
                kotlin: true,
            }),
            LibraryView::Pool | LibraryView::Copies(_) => None,
        }
    }

    /// Whether this key reads the compilation's Kotlin platform.
    pub fn is_kotlin_platform(self) -> bool {
        matches!(self.library, LibraryView::KotlinCompilation(_))
    }

    /// The build target whose platform types and mappings this view uses.
    pub fn target_platform(self, db: &'db dyn Db) -> vlie_common::TargetPlatform {
        db.file_compilations()
            .and_then(|table| {
                table
                    .compilations(db)
                    .get(self.compilation(db)?)
                    .map(|c| c.target_platform)
            })
            .unwrap_or_default()
    }

    /// The source reader's declaration view.
    pub fn source_view(self) -> SourceView {
        self.source
    }

    /// Whether this declaration view reads only supplied Kotlin member classes.
    pub(super) fn is_kotlin_reader(self) -> bool {
        self.kotlin
    }

    /// Read the pool's first library copies and keep the Kotlin source view.
    pub fn pooled(self) -> Self {
        Self {
            library: LibraryView::Pool,
            ..self
        }
    }

    /// Keep only the library choices the walk observes, preserving the
    /// caller's Kotlin source view.
    pub fn for_walk(self, db: &'db dyn Db, dependence: ViewDependence<'db>) -> Self {
        // A projected archive key has no compilation for resolving source
        // supertypes through a platform that shadows their declarations.
        if self.compilation(db).is_some() && crate::has_reader_dependent_sources(db) {
            return self;
        }
        match (dependence, self.library) {
            (ViewDependence::None, _) => self.pooled(),
            (ViewDependence::Copies(scope), LibraryView::Compilation(key)) => Self {
                library: archive_selection(db, key, false, scope)
                    .map_or(LibraryView::Pool, LibraryView::Copies),
                ..self
            },
            (ViewDependence::Copies(scope), LibraryView::KotlinCompilation(key)) => Self {
                library: archive_selection(db, key, true, scope)
                    .map_or(LibraryView::Pool, LibraryView::Copies),
                ..self
            },
            (ViewDependence::Copies(_) | ViewDependence::Compilation, _) => self,
        }
    }

    /// The same library copies viewed through the JVM projection of Kotlin source.
    pub fn jvm(self) -> Self {
        Self {
            source: SourceView::Jvm,
            ..self
        }
    }

    /// This key with each source file as its language declares it, and the
    /// same library copies: the view a member [`crate::declared_member`] maps is
    /// read in.
    pub fn declared(self) -> Self {
        Self {
            source: SourceView::Declared,
            ..self
        }
    }
}

/// The class view `key` reads through, or `None` for the pool's first copy
/// of every class.
pub fn class_view(db: &dyn Db, key: ClassViewKey<'_>) -> Option<Arc<ClassView>> {
    match key.library {
        LibraryView::Pool => None,
        LibraryView::Copies(selection) => Some(selection_class_view(db, selection)),
        LibraryView::Compilation(key) => {
            compilation_class_view(db, db.file_compilations()?, db.classpath()?, key, false)
        }
        LibraryView::KotlinCompilation(key) => {
            compilation_class_view(db, db.file_compilations()?, db.classpath()?, key, true)
        }
    }
}

/// A set of classpath positions, interned so a memoized read can take it
/// as an argument. Projecting it into a compilation view normalizes the
/// positions to ascending order and discards positions outside the pool.
#[salsa::interned(debug)]
pub struct ArchiveSet {
    #[returns(ref)]
    archives: Box<[u32]>,
}

/// Which parts of the class view determine whether two readers can share
/// a supertype walk (REQ-7912).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, salsa::SalsaValue)]
pub enum ViewDependence<'db> {
    /// Nothing: every view walks the same supertypes, so one walk under
    /// [`ClassViewKey::pooled`] serves them all.
    None,
    /// The copy a view reads of each library class whose archives hold
    /// copies with different supertypes, from among the archives of the
    /// set: two views that search those archives in the same order and hide
    /// the same ones of them walk the same supertypes.
    Copies(ArchiveSet<'db>),
    /// The compilation itself: a class-file supertype names a type a
    /// workspace source declares too, which each compilation resolves by the
    /// modules it reads.
    Compilation,
}

impl<'db> ViewDependence<'db> {
    /// What a walk that reads both what `self` and what `other` depend on
    /// depends on.
    pub fn join(self, db: &'db dyn Db, other: Self) -> Self {
        match (self, other) {
            (Self::Compilation, _) | (_, Self::Compilation) => Self::Compilation,
            (Self::None, dependence) | (dependence, Self::None) => dependence,
            (Self::Copies(a), Self::Copies(b)) if a == b => self,
            (Self::Copies(a), Self::Copies(b)) => {
                let mut union: Vec<u32> = a
                    .archives(db)
                    .iter()
                    .chain(b.archives(db))
                    .copied()
                    .collect();
                union.sort_unstable();
                union.dedup();
                Self::Copies(ArchiveSet::new(db, union.into_boxed_slice()))
            }
        }
    }
}

/// Only archives in `scope` can change this walk. Keeping the scope in
/// the key distinguishes a hidden archive from one outside the selection.
#[salsa::interned(debug)]
struct ArchiveSelection<'db> {
    #[returns(copy)]
    scope: ArchiveSet<'db>,
    #[returns(ref)]
    ordered_visible: Box<[u32]>,
}

/// Project one compilation's classpath onto the archives the walk reads.
/// Unrelated classpath edits can backdate at this boundary.
#[salsa::tracked(returns(copy))]
fn archive_selection<'db>(
    db: &'db dyn Db,
    key: CompilationKey<'db>,
    kotlin: bool,
    scope: ArchiveSet<'db>,
) -> Option<ArchiveSelection<'db>> {
    let classpath = db.classpath()?;
    let view = compilation_class_view(db, db.file_compilations()?, classpath, key, kotlin)?;
    // ArchiveSet is also a public interned key. Normalize its positions
    // against the current pool before using them to size or index a table.
    let mut archives: Vec<_> = scope
        .archives(db)
        .iter()
        .copied()
        .filter(|&index| (index as usize) < classpath.jars(db).len())
        .collect();
    archives.sort_unstable();
    archives.dedup();
    let scope = ArchiveSet::new(db, archives.into_boxed_slice());
    let mut order: Vec<_> = scope
        .archives(db)
        .iter()
        .copied()
        .filter(|&index| !view.hides(index))
        .collect();
    order.sort_by_key(|&index| (view.search_rank(index), index));
    Some(ArchiveSelection::new(db, scope, order.into_boxed_slice()))
}

/// Share one rank table per selection. Unrelated archives stay readable
/// in pool order, including those past the last slot in the sorted scope.
#[salsa::tracked(returns(clone))]
fn selection_class_view<'db>(db: &'db dyn Db, selection: ArchiveSelection<'db>) -> Arc<ClassView> {
    let scope = selection.scope(db).archives(db);
    let len = scope.last().map_or(0, |&last| last as usize + 1);
    let mut ranks = vec![ClassView::UNRANKED; len].into_boxed_slice();
    for &index in scope {
        ranks[index as usize] = ClassView::HIDDEN;
    }
    for (rank, &index) in (0u32..).zip(selection.ordered_visible(db)) {
        ranks[index as usize] = rank;
    }
    Arc::new(ClassView { ranks })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{resolve_type_id, resolve_type_id_in_view};
    use vlie_salsa::TestDb;

    /// A projected view reads only selected copies within its scope, even
    /// when a caller supplies positions out of order or outside the pool.
    #[test]
    fn projected_view_handles_invalid_archive_positions() {
        use std::collections::BTreeMap;
        use vlie_salsa::{Compilation, CompilationId, FileCompilations, JarEntry};

        let mut fixture = TestDb::new();
        let id = CompilationId {
            module: "m".into(),
            name: "main".into(),
        };
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../vlie-stubs/tests/fixtures/java-fixtures.jar");
        let jars = [
            JarEntry::new(path, [0; 16]),
            JarEntry::new("other.jar".into(), [0; 16]),
        ];
        let pool = vlie_salsa::ClasspathInput::new(fixture.db(), Arc::from(jars));
        fixture.db_mut().set_classpath(pool);
        let compilations = FileCompilations::new(
            fixture.db(),
            BTreeMap::new(),
            BTreeMap::from([(
                id.clone(),
                Compilation {
                    archives: Some(Arc::from([])),
                    ..Compilation::default()
                },
            )]),
        );
        fixture.db_mut().set_file_compilations(compilations);
        let db = fixture.db();
        let scope = ArchiveSet::new(db, &[1, u32::MAX, 0, 1][..]);
        let view = ClassViewKey::of_compilation(db, id).for_walk(db, ViewDependence::Copies(scope));
        assert!(archives_in(db, view).is_empty());
        assert!(resolve_type_id(db, "com.example", "Box").is_some());
        assert!(resolve_type_id_in_view(db, view, "com.example", "Box").is_none());
    }

    /// The schema's two property slots per column share the same type parameter
    /// and retain the body-relative declaration identity.
    #[test]
    fn dataframe_schema_decl_preserves_column_slots_and_identity() {
        use crate::type_decl;
        use vlie_salsa::{DeclOrigin, FqName, TypeId};

        let mut fixture = TestDb::new();
        let (_, file) = fixture.add_kotlin("val rows = columns() ");
        let origin = DeclOrigin::Schema {
            location: vlie_salsa::SchemaLocation {
                file,
                top_level: Some(0),
                nesting: Box::default(),
                owner: vlie_salsa::BodyOwner::Member(0),
                inner: Box::default(),
                call: 0,
            },
            columns: Arc::from(["price".into(), "count".into()]),
        };
        let fqn = FqName::from_segments("", &["<schema>"]);
        let tid = TypeId::new(fixture.db(), origin.clone(), fqn);
        let decl = type_decl(fixture.db(), tid);
        assert_eq!(decl.origin(), origin);
        assert_eq!(decl.kind(fixture.db()), crate::DeclKind::Interface);
        assert_eq!(decl.type_params(fixture.db()).len(), 2);
        let members = decl.members(fixture.db());
        assert_eq!(members.len(), 4);
        for (index, name) in ["price", "price", "count", "count"].into_iter().enumerate() {
            assert_eq!(members[index].member_index, index as u32);
            assert_eq!(members[index].name.as_str(), name);
        }
        let scalar = decl.member_type_ref(fixture.db(), 0).unwrap();
        assert!(
            matches!(scalar, crate::TypeRef::TypeVariable { ref name, .. } if name.as_str() == "T0")
        );
        assert!(matches!(
            decl.member_type_ref(fixture.db(), 1),
            Some(crate::TypeRef::Named { name, type_args, .. })
                if name.as_str() == "DataColumn" && type_args.as_ref() == [scalar]
        ));
        assert!(decl.member(fixture.db(), 4).is_none());
    }

    #[test]
    fn class_views_select_the_multi_release_entry_per_compilation() {
        use std::collections::BTreeMap;

        use vlie_salsa::{Compilation, CompilationId, FileCompilations, JarEntry};

        let mut fixture = TestDb::new();
        let db = fixture.db();
        let path = std::path::PathBuf::from("socket.jar");
        let jars = [8, 17].map(|r| JarEntry::at_release(path.clone(), [0; 16], r));
        let classpath = vlie_salsa::ClasspathInput::new(db, Arc::from(jars));
        let ids = ["test", "main"].map(|name| CompilationId {
            module: "m".into(),
            name: name.into(),
        });
        let table = ids
            .iter()
            .map(|id| {
                (
                    id.clone(),
                    Compilation {
                        archives: Some(Arc::from([path.clone()])),
                        depends_on: Vec::new(),
                        platform: None,
                        patches: Arc::default(),
                        ..Compilation::default()
                    },
                )
            })
            .collect();
        let compilations = FileCompilations::builder(BTreeMap::new(), table)
            .jar_releases(BTreeMap::from([(ids[0].clone(), 8), (ids[1].clone(), 17)]))
            .new(db);
        let views = class_views(db, compilations, classpath);
        for (index, id) in ids.iter().enumerate() {
            let view = &views.by_compilation[id];
            assert_eq!(view.ranks[index], 0);
            assert_eq!(view.ranks[1 - index], ClassView::HIDDEN);
        }
        use salsa::Setter as _;
        compilations
            .set_jar_releases(fixture.db_mut())
            .to(BTreeMap::from([(ids[0].clone(), 17), (ids[1].clone(), 17)]));
        let updated = class_views(fixture.db(), compilations, classpath);
        assert_eq!(
            updated.by_compilation[&ids[0]],
            views.by_compilation[&ids[1]]
        );
        assert_eq!(
            updated.by_compilation[&ids[1]],
            views.by_compilation[&ids[1]]
        );
    }

    #[test]
    fn equal_classpaths_share_storage_and_keep_patch_precedence() {
        use std::collections::BTreeMap;
        use vlie_salsa::{Compilation, CompilationId, FileCompilations, JarEntry};

        let db = vlie_salsa::VlieDatabase::new();
        let jars = ["a.jar", "b.jar", "patch.jar", "second-patch.jar"]
            .map(|p| JarEntry::new(p.into(), [0; 16]));
        let classpath = vlie_salsa::ClasspathInput::new(&db, Arc::from(jars));
        let id = |module: &str| CompilationId {
            module: module.into(),
            name: "main".into(),
        };
        let plain = Compilation {
            archives: Some(Arc::from(["b.jar".into(), "a.jar".into()])),
            depends_on: Vec::new(),
            patches: Default::default(),
            platform: None,
            ..Compilation::default()
        };
        let patched = Compilation {
            patches: Arc::from(["patch.jar", "second-patch.jar", "patch.jar"].map(|path| {
                vlie_salsa::PatchArchive {
                    module: "java.base".into(),
                    path: path.into(),
                }
            })),
            ..plain.clone()
        };
        let input = FileCompilations::new(
            &db,
            BTreeMap::new(),
            BTreeMap::from([
                (id("one"), plain.clone()),
                (id("two"), plain),
                (id("three"), patched),
            ]),
        );
        let views = class_views(&db, input, classpath);
        let view = |module| &views.by_compilation[&id(module)];
        assert!(Arc::ptr_eq(view("one"), view("two")));
        assert!(view("one").hides(2));
        assert!(!view("three").hides(2));
        assert!(view("three").search_rank(2) < view("three").search_rank(3));
        assert!(view("three").search_rank(3) < view("three").search_rank(1));
        assert!(view("one").search_rank(1) < view("one").search_rank(0));
    }
}
