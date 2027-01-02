// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The types an import can name (SPC-0270, SPC-0300): the top-level and
//! member types of the workspace and the classpath, which completion offers
//! with the import each needs and the import fix offers by simple name.
//!
//! A member type is imported by its qualified name like a top-level one (JLS
//! 7.5.1), so both lists hold member types (REQ-9334). A file can import only
//! a type its own compilation reads, so a test-scoped class is no candidate
//! in main code (REQ-9336), and only an accessible one (JLS 6.6.1).

use std::sync::Arc;

use rustc_hash::FxHashSet;
use smol_str::{SmolStr, format_smolstr};
use vlie_core::Language;
use vlie_declaration_index::ClassViewKey;
use vlie_salsa::{Db, DeclOrigin, InternedPath, SourceFile, TypeId};

use crate::workspace_symbols::FileSymbol;

/// One classpath type an import can name.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ClasspathType {
    /// Its simple name.
    pub simple: SmolStr,
    /// Its qualified name as source spells it, `p.Outer.Inner` for a member
    /// type.
    pub fqn: SmolStr,
    /// Its package.
    pub package: SmolStr,
}

impl ClasspathType {
    /// Whether it is a top-level type, not a member type.
    pub fn is_top_level(&self) -> bool {
        !self.classes().contains('.')
    }

    /// Its class names after the package, dotted.
    fn classes(&self) -> &str {
        self.fqn[self.package.len()..].trim_start_matches('.')
    }
}

/// `items`, unwinding a cancelled request on the way. It is asked once for
/// many items, because reading one takes less than asking.
pub fn cancellable<T>(db: &dyn Db, items: impl Iterator<Item = T>) -> impl Iterator<Item = T> {
    const STRIDE: usize = 1_024;
    items.enumerate().map(|(at, item)| {
        if at.is_multiple_of(STRIDE) {
            db.unwind_if_revision_cancelled();
        }
        item
    })
}

/// Every class on the classpath an import can name, by simple name and then
/// qualified name: the top-level classes and their member types, leaving out
/// anonymous and local classes, known Kotlin file facades and the JDK's
/// internal packages. An archive without a complete metadata map leaves
/// possible facade candidates for the later per-compilation check.
#[salsa::tracked(returns(clone))]
pub fn classpath_types(db: &dyn Db) -> Arc<[ClasspathType]> {
    let Some(classpath) = db.classpath() else {
        return Arc::from([]);
    };
    let index = vlie_library_index::classpath_class_index(db, classpath);
    let archives = vlie_library_index::classpath_jar_indexes(db, classpath);
    // Module files and metadata-only stubs describe facades without
    // opening ordinary class files. Keep a candidate if any copy could
    // be a type, because another compilation may select that copy.
    let facades: Vec<FxHashSet<&str>> = archives
        .iter()
        .map(|archive| {
            let mut names: FxHashSet<_> = archive.builtin_facades().collect();
            if let Some(module) = archive.kotlin_module() {
                for package in module.packages.keys() {
                    names.extend(module.facade_classes(package));
                }
            }
            names
        })
        .collect();
    let mut out = Vec::new();
    for binary in cancellable(db, index.classes())
        .filter(|binary| vlie_library_index::library_class_name_candidate(binary))
    {
        for copy in index.copies(binary) {
            let at = copy.jar_index as usize;
            if facades.get(at).is_some_and(|known| known.contains(binary)) {
                continue;
            }
            let Some(entry) = classpath.jars(db).get(at) else {
                continue;
            };
            let Some(name) = vlie_library_index::archive_class_name(db, entry.jar_id(db), binary)
            else {
                continue;
            };
            out.push(ClasspathType {
                simple: name.simple,
                fqn: name.fqn,
                package: name.package,
            });
        }
    }
    out.sort_unstable_by(|a, b| {
        (&a.simple, &a.fqn, &a.package).cmp(&(&b.simple, &b.fqn, &b.package))
    });
    out.dedup();
    out.into()
}

/// Whether `file` can name the classpath class `fqn`, as source spells it:
/// one an archive of `file`'s own compilation holds (REQ-9336), public or of
/// `file`'s own package, each class around a member type too (JLS 6.6.1),
/// and for a Java file one with a class file, which a type only
/// `.kotlin_builtins` declares, such as `kotlin.collections.List`, lacks. A
/// class the classpath doesn't hold is left to the caller, so this answers
/// `true`.
///
/// It decodes the class's stub, so callers ask it only of the few
/// candidates they offer, never of the whole classpath.
pub fn classpath_type_is_nameable(db: &dyn Db, file: SourceFile, fqn: &str) -> bool {
    let Some(classpath) = db.classpath() else {
        return true;
    };
    let types = classpath_types(db);
    let simple = fqn.rsplit('.').next().unwrap_or(fqn);
    let at = types.partition_point(|ty| (ty.simple.as_str(), ty.fqn.as_str()) < (simple, fqn));
    let candidates = &types[at..];
    if candidates.first().is_none_or(|ty| ty.fqn != fqn) {
        // A raw binary class omitted from the import candidate list is
        // not an eligible classpath import. Other names may be source types.
        return vlie_library_index::classpath_class_index(db, classpath)
            .location(fqn)
            .is_none();
    }
    candidates
        .iter()
        .take_while(|ty| ty.fqn == fqn)
        .any(|ty| selected_type_is_nameable(db, file, classpath, ty))
}

/// Check a candidate against the archive and member chain of the reader.
fn selected_type_is_nameable(
    db: &dyn Db,
    file: SourceFile,
    classpath: vlie_salsa::ClasspathInput,
    ty: &ClasspathType,
) -> bool {
    let mut classes = ty.classes().split('.');
    let Some(top) = classes.next() else {
        return true;
    };
    let binary = ty.classes().replace('.', "$");
    let binary = if ty.package.is_empty() {
        binary
    } else {
        format!("{}.{binary}", ty.package)
    };
    if !vlie_library_index::library_class_name_candidate(&binary) {
        return false;
    }
    let view = ClassViewKey::of_file(db, file.file_id(db));
    let Some(location) = vlie_declaration_index::class_copy_named(db, view, &binary) else {
        return false;
    };
    if file.language(db) == Language::Java && location.is_kotlin_builtin() {
        return false;
    }
    let Some(entry) = classpath.jars(db).get(location.jar_index as usize) else {
        return false;
    };
    let index = vlie_library_index::jar_class_index(db, entry.jar_id(db));
    let known_facade =
        index.builtin_facades().any(|name| name == binary)
            || index.kotlin_module().is_some_and(|module| {
                module.packages.values().flatten().any(|part| {
                    part.class == binary || part.facade.as_deref() == Some(binary.as_str())
                })
            });
    if known_facade {
        return false;
    }
    let stub = vlie_library_index::lookup_class_stub(
        db,
        entry.jar_id(db),
        InternedPath::new(db, location.class_path.clone()),
    );
    let name = if location.is_kotlin_builtin() {
        vlie_library_index::archive_class_name(db, entry.jar_id(db), &binary)
    } else {
        vlie_library_index::decoded_class_name(&binary, stub.as_deref(), |outer| {
            let copy = vlie_declaration_index::class_copy_named(db, view, outer)?;
            let entry = classpath.jars(db).get(copy.jar_index as usize)?;
            vlie_library_index::lookup_class_stub(
                db,
                entry.jar_id(db),
                InternedPath::new(db, copy.class_path),
            )
        })
    };
    let Some(name) = name else {
        return false;
    };
    if name.fqn != ty.fqn || name.package != ty.package {
        return false;
    }
    if name.is_facade(stub.as_deref().filter(|stub| !stub.parse_failed())) {
        return false;
    }
    let own_package = vlie_ide_symbol_queries::navigation::file_package(db, file);
    let Some(tid) =
        vlie_declaration_index::classpath_type_id_from(db, file.file_id(db), &ty.package, top)
    else {
        return false;
    };
    vlie_declaration_index::is_importable_from_in(db, view, tid, &own_package)
        && member_types_accessible(db, view, tid, classes, &own_package)
}

/// Whether an import in `language` can name a declaration of `package`. No
/// Java import names a type of the unnamed package or a member of one (JLS
/// 7.5.1); a Kotlin import does.
pub fn package_is_importable(language: Language, package: &str) -> bool {
    language.is_kotlin() || !package.is_empty()
}

/// The qualified name of `name` in `container`, a package or a class.
pub fn qualified(container: &str, name: &str) -> SmolStr {
    if container.is_empty() {
        name.into()
    } else {
        format_smolstr!("{container}.{name}")
    }
}

/// Whether an import in `from` can name the classpath type `ty`.
pub fn classpath_type_is_importable(db: &dyn Db, from: SourceFile, ty: &ClasspathType) -> bool {
    let Some(classpath) = db.classpath() else {
        return false;
    };
    package_is_importable(from.language(db), &ty.package)
        && classpath_types(db)
            .binary_search_by(|candidate| {
                (&candidate.simple, &candidate.fqn, &candidate.package).cmp(&(
                    &ty.simple,
                    &ty.fqn,
                    &ty.package,
                ))
            })
            .is_ok()
        && selected_type_is_nameable(db, from, classpath, ty)
}

/// Whether an import in `from` can name the workspace type `symbol` of
/// `package`.
pub fn workspace_type_is_importable(
    db: &dyn Db,
    from: SourceFile,
    symbol: &FileSymbol,
    package: &str,
) -> bool {
    package_is_importable(from.language(db), package)
        && workspace_type_is_accessible(db, from, symbol, package)
}

/// Whether `from` can access the workspace type `symbol` of
/// `package`: its top-level type is one the file's compilation and module
/// see, so a test class is none in main code (REQ-9336), and it and each
/// class around it is accessible from the file's package (JLS 6.6.1).
pub fn workspace_type_is_accessible(
    db: &dyn Db,
    from: SourceFile,
    symbol: &FileSymbol,
    package: &str,
) -> bool {
    let nested = symbol
        .container
        .strip_prefix(package)
        .map(|rest| rest.trim_start_matches('.'))
        .unwrap_or(&symbol.container);
    let mut classes = nested
        .split('.')
        .filter(|s| !s.is_empty())
        .chain(std::iter::once(symbol.name.as_str()));
    let Some(top) = classes.next() else {
        return false;
    };
    let index = vlie_declaration_index::workspace_type_index(db);
    let visible =
        vlie_declaration_index::visible_types(db, from.file_id(db), index.lookup(package, top));
    let Some(tid) = visible
        .iter()
        .copied()
        .find(|tid| matches!(tid.origin(db), DeclOrigin::Source(f) if f == symbol.file))
    else {
        return false;
    };
    let own_package = vlie_ide_symbol_queries::navigation::file_package(db, from);
    let view = ClassViewKey::of_file(db, from.file_id(db));
    vlie_declaration_index::is_importable_from_in(db, view, tid, &own_package)
        && member_types_accessible(db, view, tid, classes, &own_package)
}

/// Whether each member type `names` walks down from `tid` is declared there
/// and importable from `package`.
fn member_types_accessible<'db, 'a>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    mut tid: TypeId<'db>,
    names: impl Iterator<Item = &'a str>,
    package: &str,
) -> bool {
    for name in names {
        let Some(nested) = vlie_declaration_index::declared_nested_type_id_in(db, view, tid, name)
        else {
            return false;
        };
        if !vlie_declaration_index::is_importable_from_in(db, view, nested, package) {
            return false;
        }
        tid = nested;
    }
    true
}
