// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The item tree model, its queries and its persistence.

use std::any::Any;
use std::sync::{Arc, OnceLock};

use parking_lot::Mutex;
use vlie_core::{FileId, Language};
use vlie_item_tree::item_tree::Nullability;
use vlie_item_tree::{ItemTree, Name, TypeRef, extract_item_tree};
use vlie_parse_queries::{ParseMode, SyntaxNode};
use vlie_salsa::{SharedArtifacts, TestDb};

mod archive;
mod ast_ids;
mod compact_unit;
mod compilation_scope;
mod item_tree;
mod module_units;
mod persist;
mod persist_batch;
mod persist_checkout;
mod persist_handles;
mod persist_workspace;
mod queries;
mod shared_trees;
mod type_ref;

fn parse(path: &str, text: &str, language: Language) -> SyntaxNode {
    vlie_parse_queries::queries::parse_text(path, text, language, ParseMode::Full).cst()
}

/// The item tree of `text` in a file named `Sample`.
fn tree_of(text: &str, language: Language) -> ItemTree {
    extract_item_tree(FileId::new(0), &parse("Sample", text, language), language)
}

fn names(segments: &[&str]) -> Box<[Name]> {
    segments.iter().map(|segment| Name::new(*segment)).collect()
}

/// The simple type `name` with a known nullability.
fn simple(name: &str, nullable: Nullability) -> TypeRef {
    TypeRef::Named {
        qualifier: Box::default(),
        name: Name::new(name),
        type_args: Box::default(),
        qualifier_args: Box::default(),
        nullable,
    }
}

/// The queries a database ran, in order.
#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<String>>>);

impl Log {
    /// A database that records each query it runs here.
    fn database(&self) -> TestDb {
        let log = self.clone();
        TestDb::with_event_hook(move |event| {
            if let salsa::EventKind::WillExecute { database_key } = event.kind {
                log.0.lock().push(format!("{database_key:?}"));
            }
        })
    }

    /// How many recorded runs name `query`, and an empty log afterwards.
    fn take(&self, query: &str) -> usize {
        let prefix = format!("{query}(");
        let ran = std::mem::take(&mut *self.0.lock());
        ran.iter().filter(|key| key.starts_with(&prefix)).count()
    }

    /// The names of the recorded queries, and an empty log afterwards.
    fn names(&self) -> Vec<String> {
        std::mem::take(&mut *self.0.lock())
            .iter()
            .map(|key| key.split('(').next().unwrap_or_default().to_owned())
            .collect()
    }
}

type Artifact = Arc<dyn Any + Send + Sync>;

/// The artifacts that files with one text share, as the daemon keeps them.
#[derive(Default)]
struct SharedSlots {
    ordinary: OnceLock<Artifact>,
    module_info: OnceLock<Artifact>,
}

impl SharedSlots {
    fn slot(&self, module_info: bool) -> &OnceLock<Artifact> {
        if module_info {
            &self.module_info
        } else {
            &self.ordinary
        }
    }
}

impl SharedArtifacts for SharedSlots {
    fn item_tree(&self, module_info: bool) -> Option<Artifact> {
        self.slot(module_info).get().cloned()
    }

    fn set_item_tree(&self, module_info: bool, tree: Artifact) {
        drop(self.slot(module_info).set(tree));
    }

    fn word_filter(&self) -> Option<Artifact> {
        None
    }

    fn set_word_filter(&self, _: Artifact) {}
}
