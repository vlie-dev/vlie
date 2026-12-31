// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Library content (ADR-0448, SPC-0280): the URI a location in a library or
//! JDK class is sent under, and `workspace/textDocumentContent`, which
//! serves its text.
//!
//! A client that declares `workspace.textDocumentContent` gets a
//! `vlie-lib:` URI and fetches the read-only text from the server. Any
//! other unconfined client gets the `file:` URI of a copy written under the user
//! cache directory. A confined attachment omits locations it cannot serve.

use std::collections::VecDeque;
use std::io::{Read as _, Write as _};
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};

use async_lsp::{ErrorCode, ResponseError};
use gen_lsp_types::{
    TextDocumentContent, TextDocumentContentOptions, TextDocumentContentRefreshParams,
    TextDocumentContentRefreshRequest, TextDocumentContentRequest, TextDocumentContentResult, Uri,
    WorkspaceOptions,
};
use rustc_hash::FxHashMap;
use vlie_salsa::VlieDatabase;
use vlie_service::library::LibraryDocument;

use crate::executor::on_snapshot_to_completion;
use crate::router::Router;
use crate::server::ServerState;
use crate::uri;

/// How a request names library documents, carried with it onto another
/// thread.
#[derive(Clone, Debug, Default)]
pub struct LibraryUris {
    /// Whether the client fetches `vlie-lib` content itself.
    content: bool,
    /// Where the copies for a client without the capability are written.
    extracted: PathBuf,
}

impl LibraryUris {
    /// The library URIs for a client that does, or doesn't, fetch content,
    /// with copies under `extracted`.
    pub fn new(content: bool, extracted: PathBuf) -> Self {
        LibraryUris { content, extracted }
    }

    /// Whether this client can name library documents within its session's grants.
    pub(crate) fn locations_available(&self) -> bool {
        self.content || !vlie_common::filesystem::is_confined()
    }

    /// The URI the client opens `document` by, or `None` when a cache copy
    /// is unavailable or disallowed by worker confinement.
    pub fn uri(&self, document: &LibraryDocument) -> Option<Uri> {
        if self.content {
            return Some(uri::library(&document.path()));
        }
        if !self.locations_available() {
            return None;
        }
        extract(&self.extracted, document).map(|path| uri::from_path(&path))
    }
}

pub use vlie_service::library::extracted_root;

/// Write `document` under `root` at its own path, unless the copy there
/// already holds its text, and return the copy's path.
///
/// The copy is written to a temporary file of its own, which no other
/// write shares, and renamed into place, so two requests writing it at once
/// never leave a torn file or fail on each other's, and it is marked
/// read-only, because an edit to it changes nothing. A document whose path
/// could leave `root`, which an archive's class file can spell, gets none.
fn extract(root: &Path, document: &LibraryDocument) -> Option<PathBuf> {
    let relative = document.relative_path()?;
    let path = root.join(&relative);
    std::fs::create_dir_all(root).ok()?;
    let canonical_root = root.canonicalize().ok()?;
    let mut directory = canonical_root.clone();
    for component in relative.parent()?.components() {
        directory.push(component);
        match std::fs::create_dir(&directory) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(_) => return None,
        }
        directory = directory.canonicalize().ok()?;
        if !directory.starts_with(&canonical_root) {
            return None;
        }
    }
    let destination = directory.join(relative.file_name()?);
    if std::fs::symlink_metadata(&destination).is_ok_and(|metadata| !metadata.is_file()) {
        return None;
    }
    if copy_matches(&destination, document.text.as_bytes()) {
        return Some(path);
    }
    let mut temporary = tempfile::NamedTempFile::new_in(&directory).ok()?;
    temporary.write_all(document.text.as_bytes()).ok()?;
    let file = temporary.as_file();
    let mut permissions = file.metadata().ok()?.permissions();
    permissions.set_readonly(true);
    file.set_permissions(permissions).ok()?;
    make_replaceable(&destination);
    // A failed rename deletes the temporary file with it.
    temporary.persist(&destination).ok()?;
    Some(path)
}

/// Compare an existing read-only copy using bounded scratch space.
fn copy_matches(path: &Path, text: &[u8]) -> bool {
    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    if !file.metadata().is_ok_and(|metadata| {
        metadata.permissions().readonly() && metadata.len() == text.len() as u64
    }) {
        return false;
    }
    let mut buffer = [0; 8192];
    for expected in text.chunks(buffer.len()) {
        let actual = &mut buffer[..expected.len()];
        if file.read_exact(actual).is_err() || actual != expected {
            return false;
        }
    }
    file.read(&mut buffer[..1]).is_ok_and(|read| read == 0)
}

/// Clear the read-only attribute of an earlier copy at `path`, because
/// Windows refuses to rename a file over a read-only one.
#[cfg(windows)]
fn make_replaceable(path: &Path) {
    if let Ok(metadata) = std::fs::metadata(path) {
        let mut permissions = metadata.permissions();
        #[expect(
            clippy::permissions_set_readonly_false,
            reason = "on Windows this clears the one read-only attribute, which leaves the file writable by nobody the attribute didn't already allow"
        )]
        permissions.set_readonly(false);
        let _ = std::fs::set_permissions(path, permissions);
    }
}

/// Other platforms rename over a read-only file, because the rename needs
/// only the directory's permission.
#[cfg(not(windows))]
fn make_replaceable(_: &Path) {}

/// Put the `vlie-lib` scheme in `workspace` for a client that fetches
/// content.
pub fn advertise(state: &ServerState, workspace: &mut WorkspaceOptions) {
    if declares_content(state) {
        workspace.text_document_content =
            Some(TextDocumentContent::Options(TextDocumentContentOptions {
                schemes: vec![uri::LIBRARY_SCHEME.to_owned()],
            }));
    }
}

/// Whether the client declares `workspace.textDocumentContent`, an object
/// whose presence is the declaration.
pub(crate) fn declares_content(state: &ServerState) -> bool {
    state.client.filter().negotiated().text_document_content
}

/// Bound the served-document table even when a client fetches library
/// documents without sending matching `didClose` notifications.
const MAX_SERVED: usize = 256;

/// The library documents the client was served, by `vlie-lib` path, each
/// with the hash of the text it got, so a change to that text is found
/// after the project model changes (REQ-9875).
#[derive(Debug, Default)]
pub struct Served {
    texts: FxHashMap<String, u64>,
    order: VecDeque<String>,
}

impl Served {
    /// Record that the client got text hashing to `hash` for `path`.
    pub(crate) fn serve(&mut self, path: String, hash: u64) {
        if self.texts.insert(path.clone(), hash).is_some() {
            self.order.retain(|existing| existing != &path);
        } else {
            while self.texts.len() > MAX_SERVED
                && let Some(oldest) = self.order.pop_front()
            {
                self.texts.remove(&oldest);
            }
        }
        self.order.push_back(path);
    }

    /// Forget the document at `path`, which the client closed.
    pub(crate) fn forget(&mut self, path: &str) {
        if self.texts.remove(path).is_some() {
            self.order.retain(|existing| existing != path);
        }
    }

    /// How many documents the client was served and hasn't closed.
    pub(crate) fn len(&self) -> usize {
        self.texts.len()
    }
}

/// The client got `text` for the document at the path.
struct ContentServed(String, u64);

fn text_hash(text: &str) -> u64 {
    xxhash_rust::xxh3::xxh3_64(text.as_bytes())
}

/// The served documents whose text `db` now gives differently.
/// A document the classpath no longer holds is left out: a
/// refresh would only fetch an error.
fn changed(db: &VlieDatabase, served: &[(String, u64)]) -> Vec<String> {
    served
        .iter()
        .filter_map(|(path, hash)| {
            let document = vlie_service::library::library_document_at(db, path)?;
            let now = text_hash(&document.text);
            (now != *hash).then(|| path.clone())
        })
        .collect()
}

/// Ask the client to fetch again each served document whose text the
/// current project model changes, such as a stub a newly synced source
/// archive replaces (REQ-9875).
pub fn refresh(state: &mut ServerState) {
    if state.library.texts.is_empty() || !declares_content(state) {
        return;
    }
    let served: Vec<(String, u64)> = state
        .library
        .texts
        .iter()
        .map(|(path, hash)| (path.clone(), *hash))
        .collect();
    // The rendering reads every served class's stub, so it's a job. No edit
    // refreshes library documents again, so any change reruns it.
    let reruns = crate::executor::Reruns::ALWAYS;
    crate::executor::spawn_job(state, "library refresh", reruns, move |db| {
        Rerendered(changed(db, &served))
    });
}

/// The served documents a refresh found changed.
struct Rerendered(Vec<String>);

/// Ask the client to fetch each changed document again. Only the content
/// handler records a new served hash, when the client fetches its text.
fn ask_to_refetch(state: &mut ServerState, changed: Vec<String>) {
    let changed: Vec<_> = changed
        .into_iter()
        .filter(|path| state.library.texts.contains_key(path))
        .collect();
    if changed.is_empty() {
        return;
    }
    let client = state.client.clone();
    vlie_common::context::spawn(async move {
        for path in &changed {
            let params = TextDocumentContentRefreshParams {
                uri: uri::library(path),
            };
            if let Err(e) = client
                .request::<TextDocumentContentRefreshRequest>(params)
                .await
            {
                tracing::debug!("the client refused a library content refresh: {e}");
            }
        }
    });
}

/// Register `workspace/textDocumentContent`.
pub fn register(router: &mut Router<ServerState>) {
    router
        .request::<TextDocumentContentRequest, _>(|state, params| {
            let client = state.client.clone();
            let path = uri::library_path(&params.uri);
            let found = path.clone().map(|path| {
                // A library URI is stable across a reload, while the
                // classpath can be empty until the new index is installed.
                on_snapshot_to_completion::<TextDocumentContentRequest, _, _, _>(state, move |_| {
                    let path = path.clone();
                    move |db| vlie_service::library::library_document_at(db, &path)
                })
            });
            async move {
                let (Some(path), Some(found)) = (path, found) else {
                    return Err(ResponseError::new(
                        ErrorCode::INVALID_PARAMS,
                        format_args!("{} is not a {} URI", params.uri.0, uri::LIBRARY_SCHEME),
                    ));
                };
                let document = found.await?;
                match document {
                    Some(document) => {
                        let _ = client.emit(ContentServed(path, text_hash(&document.text)));
                        Ok(TextDocumentContentResult {
                            text: document.text.to_string(),
                        })
                    }
                    None => Err(ResponseError::new(
                        ErrorCode::INVALID_PARAMS,
                        format_args!("no library class on the classpath at {path}"),
                    )),
                }
            }
        })
        .event::<ContentServed>(|state, ContentServed(path, hash)| {
            state.library.serve(path, hash);
            ControlFlow::Continue(())
        });
    // A later refresh, after another project change, supersedes this one.
    crate::executor::on_job::<Rerendered>(router, |state, Rerendered(changed)| {
        ask_to_refetch(state, changed);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn document(text: &str) -> LibraryDocument {
        LibraryDocument {
            archive: "0a1b".into(),
            binary_name: "java/lang/String".into(),
            language: vlie_common::Language::Java,
            text: text.into(),
            from_source: true,
        }
    }

    /// ADR-0448: a client without the capability gets a read-only copy at
    /// a `file:` URI, written again when the text changes.
    #[test]
    fn a_client_without_content_gets_an_extracted_copy() {
        let root = tempfile::tempdir().unwrap();
        let uris = LibraryUris::new(false, root.path().to_path_buf());
        let first = uris.uri(&document("class String {}")).unwrap();
        let path = uri::to_path(&first).unwrap();
        assert_eq!(path, root.path().join("0a1b/java/lang/String.java"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "class String {}");
        assert!(std::fs::metadata(&path).unwrap().permissions().readonly());
        let again = uris.uri(&document("final class String {}")).unwrap();
        assert_eq!(again, first);
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "final class String {}"
        );
    }

    /// Two writes of one document's copy at once each get their own
    /// temporary file: one write's read-only temporary file, left where a
    /// name shared by the process would put it, doesn't fail the other.
    #[test]
    fn two_writes_of_one_copy_both_succeed() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("0a1b/java/lang/String.java");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let held = path.with_extension(format!("{}.tmp", std::process::id()));
        std::fs::write(&held, "class String {}").unwrap();
        let mut permissions = std::fs::metadata(&held).unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&held, permissions).unwrap();
        assert_eq!(
            extract(root.path(), &document("class String {}")),
            Some(path.clone())
        );
        let writers: Vec<_> = (0..8)
            .map(|n| {
                let root = root.path().to_path_buf();
                std::thread::spawn(move || {
                    extract(
                        &root,
                        &document(&format!("class String {{ int n = {n}; }}")),
                    )
                })
            })
            .collect();
        for writer in writers {
            assert_eq!(writer.join().unwrap(), Some(path.clone()));
        }
    }

    /// A binary name an archive's class file spells to climb out of the
    /// copies' directory gets no copy, and nothing is written outside it.
    #[test]
    fn a_climbing_binary_name_gets_no_copy() {
        let parent = tempfile::tempdir().unwrap();
        let root = parent.path().join("library");
        let mut climbing = document("class Evil {}");
        climbing.binary_name = "../../evil".into();
        assert_eq!(extract(&root, &climbing), None);
        assert!(!parent.path().join("evil.java").exists());
        assert!(!root.exists());
    }

    /// REQ-9875: a served document whose text the classpath now gives
    /// differently is found changed, and one served as it
    /// is now isn't. A machine without a JDK has no class to serve.
    #[test]
    fn a_served_document_with_new_text_is_changed() {
        let Some(image) = vlie_stubs::detect_jdk().path().map(Path::to_path_buf) else {
            return;
        };
        let mut db = VlieDatabase::new();
        let entry = vlie_salsa::JarEntry::new(image, [9u8; 16]);
        let jars: std::sync::Arc<[vlie_salsa::JarEntry]> = std::sync::Arc::from(vec![entry]);
        let classpath = vlie_salsa::ClasspathInput::new(&db, jars);
        db.set_classpath(classpath);
        let path = format!("/{}/java/lang/String.java", "09".repeat(16));
        let now = vlie_service::library::library_document_at(&db, &path).unwrap();
        let hash = text_hash(&now.text);
        assert!(changed(&db, &[(path.clone(), hash)]).is_empty());
        // The text a stub had before a source archive replaced it.
        assert_eq!(changed(&db, &[(path.clone(), hash ^ 1)]), [path]);
        let gone = format!("/{}/java/lang/NoSuchClass.java", "09".repeat(16));
        assert!(changed(&db, &[(gone, 0)]).is_empty());
    }

    #[test]
    fn a_client_with_content_gets_a_library_uri() {
        let uris = LibraryUris::new(true, PathBuf::new());
        let uri = uris.uri(&document("")).unwrap();
        assert_eq!(uri.0, "vlie-lib:///0a1b/java/lang/String.java");
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_cache_directory_cannot_escape_the_library_root() {
        let parent = tempfile::tempdir().unwrap();
        let root = parent.path().join("library");
        let outside = parent.path().join("outside");
        std::fs::create_dir_all(root.join("0a1b")).unwrap();
        std::fs::create_dir(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, root.join("0a1b/java")).unwrap();
        assert_eq!(extract(&root, &document("class String {}")), None);
        assert!(!outside.join("lang").exists());
    }

    #[test]
    fn served_cache_evicts_oldest_beyond_cap() {
        let mut served = Served::default();
        for index in 0..MAX_SERVED {
            served.serve(format!("doc/{index}.java"), index as u64);
        }
        assert_eq!(served.len(), MAX_SERVED);

        // Refreshing the oldest entry promotes it so the next oldest evicts instead.
        served.serve("doc/0.java".to_owned(), 999);
        assert_eq!(served.len(), MAX_SERVED);

        served.serve(format!("doc/{MAX_SERVED}.java"), MAX_SERVED as u64);
        assert_eq!(served.len(), MAX_SERVED);
        assert_eq!(served.order.len(), MAX_SERVED);
        assert_eq!(served.texts.get("doc/0.java"), Some(&999));
        assert!(!served.texts.contains_key("doc/1.java"));
        assert!(served.texts.contains_key(&format!("doc/{MAX_SERVED}.java")));

        served.forget("doc/0.java");
        assert_eq!(served.len(), MAX_SERVED - 1);
        assert_eq!(served.order.len(), MAX_SERVED - 1);
    }
}
