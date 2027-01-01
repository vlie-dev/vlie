// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Lightweight test database helpers.
//!
//! [`TestDb`] wraps [`VlieDatabase`] with convenience constructors so
//! individual tests do not need to repeat file-creation boilerplate and can
//! stay focused on the behavior under test.

use std::sync::Arc;

use parking_lot::Mutex;
use salsa::Setter as _;
use vlie_core::ContentHash;
use vlie_fixtures::split_multi_file_fixture;

use crate::{
    AvailabilityLevel, FileId, Language, SourceFile, VfsChange, VlieDatabase, Workspace,
    apply_vfs_changes,
};

/// A test-only wrapper around [`VlieDatabase`] with convenience helpers.
pub struct TestDb {
    inner: VlieDatabase,
    next_file_id: u32,
}

impl TestDb {
    /// Create an empty `TestDb` at [`AvailabilityLevel::FullSemantic`].
    pub fn new() -> Self {
        Self::at_availability(AvailabilityLevel::FullSemantic)
    }

    /// Start a test at a particular point in editor startup.
    pub fn at_availability(level: AvailabilityLevel) -> Self {
        Self::from_database(VlieDatabase::new(), level)
    }

    fn from_database(mut db: VlieDatabase, level: AvailabilityLevel) -> Self {
        db.set_availability(level);
        Self {
            inner: db,
            next_file_id: 0,
        }
    }

    /// Create an empty `TestDb`, as [`TestDb::new`] does, whose database
    /// pushes each query it executes onto `logs` while `logs` holds a list.
    pub fn with_logs(logs: Arc<Mutex<Option<Vec<String>>>>) -> Self {
        Self::with_logs_at(logs, AvailabilityLevel::FullSemantic)
    }

    /// Record queries while exercising a partial editor workspace.
    pub fn with_logs_at(logs: Arc<Mutex<Option<Vec<String>>>>, level: AvailabilityLevel) -> Self {
        Self::from_database(VlieDatabase::with_logs(logs), level)
    }

    /// Create an empty `TestDb`, as [`TestDb::new`] does, whose database
    /// calls `hook` with each Salsa event.
    pub fn with_event_hook(hook: impl Fn(salsa::Event) + Send + Sync + 'static) -> Self {
        Self::from_database(
            VlieDatabase::with_event_hook(hook),
            AvailabilityLevel::FullSemantic,
        )
    }

    /// Add a single Java source file and return its `(SourceFile, FileId)`.
    pub fn add_java(&mut self, content: &str) -> (SourceFile, FileId) {
        self.add_file(content, Language::Java)
    }

    /// Add a single Kotlin source file and return its `(SourceFile, FileId)`.
    pub fn add_kotlin(&mut self, content: &str) -> (SourceFile, FileId) {
        self.add_file(content, Language::Kotlin)
    }

    /// Add a source file with an explicit language and return its `(SourceFile, FileId)`.
    ///
    /// Use this when the language is determined at runtime (e.g., from a multi-file fixture).
    pub fn add_file_lang(&mut self, content: &str, language: Language) -> (SourceFile, FileId) {
        self.add_file(content, language)
    }

    /// Build a `TestDb` containing exactly one Java file, returning the db
    /// and the `SourceFile` handle.
    pub fn single_java(content: &str) -> (Self, SourceFile) {
        let mut db = Self::new();
        let (sf, _) = db.add_java(content);
        (db, sf)
    }

    /// Build a `TestDb` containing exactly one Kotlin file, returning the db
    /// and the `SourceFile` handle.
    pub fn single_kotlin(content: &str) -> (Self, SourceFile) {
        let mut db = Self::new();
        let (sf, _) = db.add_kotlin(content);
        (db, sf)
    }

    /// Access the underlying [`VlieDatabase`].
    pub fn db(&self) -> &VlieDatabase {
        &self.inner
    }

    /// Mutably access the underlying [`VlieDatabase`].
    pub fn db_mut(&mut self) -> &mut VlieDatabase {
        &mut self.inner
    }

    /// Replace `file`'s text and content hash, as an editor change sets the
    /// file's input, so the next query revalidates every memo that read it.
    pub fn set_file_text(&mut self, file: SourceFile, text: &str) {
        let content: Arc<str> = Arc::from(text);
        file.set_content_hash(&mut self.inner)
            .to(ContentHash::of(&content));
        file.set_text(&mut self.inner)
            .to(crate::SourceText::Loaded(content));
        if file.raw_undecodable(&self.inner).is_some() {
            file.set_raw_undecodable(&mut self.inner).to(None);
        }
        if file.reparse_base(&self.inner).is_some() {
            file.set_reparse_base(&mut self.inner).to(None);
        }
        if file.shared(&self.inner).is_some() {
            file.set_shared(&mut self.inner).to(None);
        }
    }

    /// Give `file` the byte sequences its encoding couldn't map, as reading
    /// it from disk does (REQ-8271).
    pub fn set_file_undecodable(
        &mut self,
        file: SourceFile,
        undecodable: Option<Arc<vlie_core::Undecodable>>,
    ) {
        file.set_raw_undecodable(&mut self.inner).to(undecodable);
    }

    /// Apply a batch of VFS changes to the inner database.
    pub fn apply_vfs_changes(&mut self, changes: &[VfsChange]) {
        apply_vfs_changes(&mut self.inner, changes);
    }

    /// Register all files currently added to this test DB as the workspace.
    ///
    /// Must be called after all `add_java`/`add_kotlin` calls whose files
    /// should participate in `workspace_type_index` resolution.
    pub fn seal_workspace(&mut self) {
        let files: Arc<[FileId]> = (0..self.next_file_id).map(FileId::new).collect();
        let w = Workspace::new(&self.inner, files);
        use crate::Db;
        self.inner.set_workspace(w);
    }

    /// Load all embedded files from a multi-file gold fixture into this `TestDb`.
    ///
    /// See [`split_multi_file_fixture`] for the marker convention. Each embedded
    /// file's marker name (when present) becomes its [`SourceFile::path`], so
    /// module/source-root attribution works in fixtures. Returns the `SourceFile`
    /// handles in document order (same order as the embedded files).
    pub fn load_fixture(&mut self, source: &str, default_lang: Language) -> Vec<SourceFile> {
        split_multi_file_fixture(source, default_lang)
            .into_iter()
            .map(|f| {
                let path = f.name.clone().unwrap_or_default();
                let (sf, _) = self.add_file_at(&path, &f.content, f.language);
                sf
            })
            .collect()
    }

    /// Add a source file at an explicit workspace path (e.g.
    /// `moduleA/com/example/Foo.java`), driving source-root / module attribution.
    pub fn add_file_at(
        &mut self,
        path: &str,
        content: &str,
        language: Language,
    ) -> (SourceFile, FileId) {
        self.add_file_impl(path, content, language)
    }

    fn add_file(&mut self, content: &str, language: Language) -> (SourceFile, FileId) {
        // Synthetic path for path-less fixtures: a single default source root.
        let ext = match language {
            Language::Kotlin | Language::KotlinScript => "kt",
            _ => "java",
        };
        let path = format!("src/File{}.{}", self.next_file_id, ext);
        self.add_file_impl(&path, content, language)
    }

    fn add_file_impl(
        &mut self,
        path: &str,
        content: &str,
        language: Language,
    ) -> (SourceFile, FileId) {
        let file_id = FileId::new(self.next_file_id);
        self.next_file_id += 1;
        let arc: Arc<str> = Arc::from(content);
        let sf = SourceFile::new(
            &self.inner,
            file_id,
            crate::SourceText::Loaded(arc),
            ContentHash::of(content),
            language,
            smol_str::SmolStr::new(path),
        );
        self.inner.insert_file(file_id, sf);
        (sf, file_id)
    }
}

impl Default for TestDb {
    fn default() -> Self {
        Self::new()
    }
}

impl std::ops::Deref for TestDb {
    type Target = VlieDatabase;
    fn deref(&self) -> &VlieDatabase {
        &self.inner
    }
}

impl std::ops::DerefMut for TestDb {
    fn deref_mut(&mut self) -> &mut VlieDatabase {
        &mut self.inner
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use salsa::Setter;

    #[test]
    fn single_java_creates_db_with_file() {
        let (db, sf) = TestDb::single_java("public class Foo {}");
        assert_eq!(sf.language(db.db()), Language::Java);
        assert_eq!(sf.content(db.db()).as_ref(), "public class Foo {}");
    }

    #[test]
    fn single_kotlin_creates_db_with_file() {
        let (db, sf) = TestDb::single_kotlin("class Foo");
        assert_eq!(sf.language(db.db()), Language::Kotlin);
        assert_eq!(sf.content(db.db()).as_ref(), "class Foo");
    }

    #[test]
    fn add_multiple_files() {
        let mut db = TestDb::new();
        let (sf1, id1) = db.add_java("class A {}");
        let (sf2, id2) = db.add_kotlin("class B");
        assert_ne!(id1, id2);
        assert_eq!(sf1.language(db.db()), Language::Java);
        assert_eq!(sf2.language(db.db()), Language::Kotlin);
    }

    #[test]
    fn availability_defaults_to_full_semantics() {
        let db = TestDb::new();
        assert_eq!(db.db().availability(), AvailabilityLevel::FullSemantic);
        let db = TestDb::at_availability(AvailabilityLevel::OpenFilesParsed);
        assert_eq!(db.db().availability(), AvailabilityLevel::OpenFilesParsed);
    }

    #[test]
    fn setter_invalidates_properly() {
        let (mut db, sf) = TestDb::single_java("class A {}");
        let new_content: Arc<str> = Arc::from("class B {}");
        sf.set_text(db.db_mut())
            .to(crate::SourceText::Loaded(new_content.clone()));
        sf.set_content_hash(db.db_mut())
            .to(ContentHash::of(&new_content));
        assert_eq!(sf.content(db.db()).as_ref(), "class B {}");
    }

    #[test]
    fn set_file_text_clears_transient_state_and_load_fixture_splits_files() {
        struct DummyArtifacts;
        impl crate::SharedArtifacts for DummyArtifacts {
            fn item_tree(&self, _: bool) -> Option<Arc<dyn std::any::Any + Send + Sync>> {
                None
            }
            fn set_item_tree(&self, _: bool, _: Arc<dyn std::any::Any + Send + Sync>) {}
            fn word_filter(&self) -> Option<Arc<dyn std::any::Any + Send + Sync>> {
                None
            }
            fn set_word_filter(&self, _: Arc<dyn std::any::Any + Send + Sync>) {}
        }

        let mut db = TestDb::new();
        let (sf, _) = db.add_java("class A {}");
        db.set_file_undecodable(
            sf,
            Some(Arc::new(vlie_core::Undecodable {
                encoding: smol_str::SmolStr::new("UTF-8"),
                sequences: Box::new([]),
            })),
        );
        sf.set_reparse_base(db.db_mut())
            .to(Some(Arc::new(crate::ReparseBase {
                language: Language::Java,
                green: rowan::GreenNode::new(rowan::SyntaxKind(0), []),
                errors: Arc::from([]),
                diet_green: rowan::GreenNode::new(rowan::SyntaxKind(0), []),
                diet_errors: Arc::from([]),
                old_text: Arc::from("class A {}"),
                edit_range: rowan::TextRange::default(),
                inserted: Arc::from(""),
                tokens: None,
            })));
        sf.set_shared(db.db_mut()).to(Some(crate::SharedContent {
            content_hash: ContentHash::of("class A {}"),
            language: Language::Java,
            artifacts: Arc::new(DummyArtifacts),
        }));
        assert!(sf.undecodable(db.db()).is_some());
        assert!(sf.reparse_base(db.db()).is_some());
        assert!(sf.shared(db.db()).is_some());

        db.set_file_text(sf, "class B {}");
        assert_eq!(sf.content(db.db()).as_ref(), "class B {}");
        assert!(sf.undecodable(db.db()).is_none());
        assert!(sf.reparse_base(db.db()).is_none());
        assert!(sf.shared(db.db()).is_none());

        let fixture =
            "// ===== file: A.java =====\nclass A {}\n// ===== file: B.kt =====\nclass B\n";
        let files = db.load_fixture(fixture, Language::Java);
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].path(db.db()), "A.java");
        assert_eq!(files[0].language(db.db()), Language::Java);
        assert_eq!(files[1].path(db.db()), "B.kt");
        assert_eq!(files[1].language(db.db()), Language::Kotlin);
        db.seal_workspace();
        assert_eq!(db.db().workspace_handle().unwrap().files(db.db()).len(), 3);
    }
}
