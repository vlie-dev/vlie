// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The archives of sources a search reads, and the document that shows each
//! file in them.

use std::path::PathBuf;
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_binary_archives::JarClassIndex;
use vlie_binary_declarations::ClassStub;
use vlie_core::Language;
use vlie_item_tree::Item;
use vlie_salsa::Db;

use super::sources::{
    ArchivedSource, LibrarySourceReader, SourceClass, SourceLayout, Sources,
    attached_sources_with_reader,
};
use super::{archive_hex, class_stub, document_path, parse_document_path};

/// An archive of sources with the classpath's views of the classes in it.
pub struct SourceArchive {
    path: PathBuf,
    layout: SourceLayout,
    views: Vec<View>,
}

/// One classpath entry, by its place in the classpath, with the name a
/// document path gives it and its classes.
struct View {
    jar_index: u32,
    archive: SmolStr,
    classes: Arc<JarClassIndex>,
}

/// The archives of sources that the classpath's entries carry, in classpath
/// order. Several entries, as the release views of a multi-release archive or
/// the source sets of a multiplatform one, can carry the same one, which is
/// listed once with all of them.
///
/// Two entries of the same content have one name, by which a path opens the
/// first, so only that one is a view.
pub fn source_archives(db: &dyn Db, reader: &dyn LibrarySourceReader) -> Vec<SourceArchive> {
    let Some(classpath) = db.classpath() else {
        return Vec::new();
    };
    let mut archives: Vec<SourceArchive> = Vec::new();
    let mut places: FxHashMap<(PathBuf, SourceLayout), usize> = FxHashMap::default();
    let mut names: FxHashSet<SmolStr> = FxHashSet::default();
    for (jar_index, entry) in (0u32..).zip(classpath.jars(db).iter()) {
        db.unwind_if_revision_cancelled();
        let Some(archive) = archive_hex(db, jar_index) else {
            continue;
        };
        if !names.insert(archive.clone()) {
            continue;
        }
        let Some((path, layout)) = attached_sources_with_reader(entry, reader) else {
            continue;
        };
        let place = *places
            .entry((path, layout))
            .or_insert_with_key(|(path, _)| {
                archives.push(SourceArchive {
                    path: path.clone(),
                    layout,
                    views: Vec::new(),
                });
                archives.len() - 1
            });
        archives[place].views.push(View {
            jar_index,
            archive,
            classes: vlie_library_index::jar_class_index(db, entry.jar_id(db)),
        });
    }
    archives
}

impl SourceArchive {
    /// Open the source entries through the same port used for attachment discovery.
    pub fn open(&self, reader: &dyn LibrarySourceReader) -> Option<Sources> {
        Sources::open_with(&self.path, reader)
    }

    /// The path of a document that shows `source`, a file of `sources`: that
    /// of the class the file is named after or else of the first class it
    /// declares, in the first view that has one. `None` for a file that no
    /// class's document shows, as one that declares no class of the
    /// classpath, or one whose classes have another file.
    pub fn document_of(
        &self,
        db: &dyn Db,
        sources: &mut Sources,
        source: &ArchivedSource,
    ) -> Option<String> {
        let named_after = self.class_named_after(source);
        let mut declared: Option<Vec<String>> = None;
        for view in &self.views {
            let mut shown = named_after
                .iter()
                .find(|name| self.shows(db, sources, source, view, name))
                .cloned();
            if shown.is_none() {
                let declared = declared.get_or_insert_with(|| declared_classes(source));
                shown = declared
                    .iter()
                    .flat_map(|name| std::iter::once(name.clone()).chain(view.parts(db, name)))
                    .find(|name| self.shows(db, sources, source, view, name));
            }
            if let Some(name) = shown {
                let internal = name.replace('.', "/");
                let path = document_path(&view.archive, &internal, source.language());
                // A name that no path of a client may spell opens nothing.
                return parse_document_path(&path).is_some().then_some(path);
            }
        }
        None
    }

    /// The binary name of the class that a file at the path of `source` would
    /// be named after.
    fn class_named_after(&self, source: &ArchivedSource) -> Option<String> {
        let path = match self.layout {
            SourceLayout::Packages => source.name(),
            SourceLayout::Modules => source.name().split_once('/')?.1,
        };
        Some(path.rsplit_once('.')?.0.replace('/', "."))
    }

    /// Whether the document of the class `binary_name` of `view` shows
    /// `source`.
    fn shows(
        &self,
        db: &dyn Db,
        sources: &mut Sources,
        source: &ArchivedSource,
        view: &View,
        binary_name: &str,
    ) -> bool {
        db.unwind_if_revision_cancelled();
        let mut found = || {
            let class_path = view.classes.class_path_for(binary_name)?;
            let stub = view.stub(db, class_path)?;
            let entry = db.classpath()?.jars(db).get(view.jar_index as usize)?;
            let class = SourceClass::new(entry, self.layout, class_path, binary_name, &stub);
            sources.shown(db, &class)
        };
        found().is_some_and(|shown| shown.name() == source.name())
    }
}

impl View {
    fn stub(&self, db: &dyn Db, class_path: &str) -> Option<Arc<ClassStub>> {
        class_stub(db, self.jar_index, &SmolStr::new(class_path))
    }

    /// The classes of the files that make up the multi-file facade
    /// `binary_name`, each of which has a document of its own.
    fn parts(&self, db: &dyn Db, binary_name: &str) -> impl Iterator<Item = String> {
        let facade = self.classes.class_path_for(binary_name);
        let info = facade
            .and_then(|class_path| self.stub(db, class_path))
            .and_then(|stub| stub.kotlin_info.as_ref().map(|i| i.multifile_parts.clone()));
        info.into_iter().flatten().map(String::from)
    }
}

/// The binary names of the top-level classes `source` declares, a Kotlin
/// file's facade last.
fn declared_classes(source: &ArchivedSource) -> Vec<String> {
    let parsed = source.parsed();
    let mut names: Vec<SmolStr> = parsed
        .tree
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Class(class) => Some(class.name.as_ref()?.as_str().into()),
            _ => None,
        })
        .collect();
    if source.language() == Language::Kotlin {
        let file_name = source.name().rsplit('/').next().unwrap_or_default();
        names.push(vlie_item_tree::jvm_names::file_facade_class_name(
            &parsed.tree.file_annotations,
            file_name,
        ));
    }
    let package = parsed.package();
    if package.is_empty() {
        return names.into_iter().map(String::from).collect();
    }
    names
        .into_iter()
        .map(|name| format!("{package}.{name}"))
        .collect()
}
