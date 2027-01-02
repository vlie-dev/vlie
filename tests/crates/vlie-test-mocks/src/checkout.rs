// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! In-memory checkout persistence with atomic writes and shared references.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use parking_lot::Mutex;
use rustc_hash::{FxHashMap, FxHashSet};
use vlie_item_tree::persist::{CheckoutPort, CheckoutWriter, relative_path_below};
use vlie_salsa::{CompilationId, PersistedReader};
use vlie_store::{Checkout, CheckoutId, FileReference, StoreError, Table};

#[derive(Clone, Default)]
struct State {
    values: FxHashMap<(Table, Vec<u8>), Vec<u8>>,
    references: FxHashMap<(CheckoutId, [u8; 16]), [u8; 16]>,
}

#[derive(Default)]
struct MemoryStore {
    state: Mutex<State>,
    corrupt: AtomicBool,
}

struct Reader {
    store: Arc<MemoryStore>,
    root: String,
}

impl PersistedReader for Reader {
    fn identity(&self, path: &str, compilation: Option<&CompilationId>) -> [u8; 16] {
        let compilation = compilation.map(|id| {
            (
                relative_path_below(&self.root, &id.module),
                id.name.as_str(),
            )
        });
        vlie_store::path_identity(compilation, relative_path_below(&self.root, path))
    }

    fn read_bytes(&self, table: &str, key: &[u8], read: &mut dyn FnMut(&[u8]) -> bool) -> bool {
        let Some(table) = Table::from_name(table) else {
            return false;
        };
        if self.is_corrupt() {
            return false;
        }
        let state = self.store.state.lock();
        let Some(bytes) = state.values.get(&(table, key.to_vec())) else {
            return false;
        };
        if read(bytes) {
            return true;
        }
        self.store.corrupt.store(true, Ordering::Release);
        false
    }

    fn is_corrupt(&self) -> bool {
        self.store.corrupt.load(Ordering::Acquire)
    }
}

/// The in-memory port for one checkout. Sibling checkouts share its values
/// and references, and a failed transaction commits no mutation.
pub struct MemoryCheckout {
    checkout: Checkout,
    reader: Arc<Reader>,
}

impl MemoryCheckout {
    /// A checkout of an empty store at a logical root.
    pub fn new(root: &Path) -> Self {
        Self::at(root, Arc::default())
    }

    fn at(root: &Path, store: Arc<MemoryStore>) -> Self {
        Self {
            checkout: Checkout::new(root),
            reader: Arc::new(Reader {
                store,
                root: vlie_core::logical_path(root).to_string(),
            }),
        }
    }

    /// Another checkout sharing the same store.
    pub fn sibling(&self, root: &Path) -> Self {
        Self::at(root, Arc::clone(&self.reader.store))
    }
}

impl CheckoutPort for MemoryCheckout {
    fn checkout(&self) -> &Checkout {
        &self.checkout
    }
    fn identity(&self, path: &str, compilation: Option<&CompilationId>) -> [u8; 16] {
        self.reader.identity(path, compilation)
    }
    fn reader(&self) -> Arc<dyn PersistedReader> {
        self.reader.clone()
    }
    fn masks(&self, keys: &[Vec<u8>], tables: &[Table]) -> Vec<u16> {
        if self.reader.is_corrupt() {
            return vec![0; keys.len()];
        }
        let state = self.reader.store.state.lock();
        keys.iter()
            .map(|key| {
                tables
                    .iter()
                    .filter(|&&table| state.values.contains_key(&(table, key.clone())))
                    .fold(0, |mask, table| mask | table.bit())
            })
            .collect()
    }
    fn holds(&self, files: &[FileReference]) -> Result<bool, StoreError> {
        let state = self.reader.store.state.lock();
        if self.reader.is_corrupt() {
            return Err(StoreError::Corrupt { table: "data.mdb" });
        }
        Ok(files.iter().all(|file| {
            state.references.get(&(self.checkout.id(), file.identity)) == Some(&file.content)
        }))
    }
    fn transaction(
        &self,
        write: &mut dyn FnMut(&mut dyn CheckoutWriter) -> Result<(), StoreError>,
    ) -> Result<(), StoreError> {
        let mut state = self.reader.store.state.lock();
        if self.reader.is_corrupt() {
            return Err(StoreError::Corrupt { table: "data.mdb" });
        }
        let mut staged = state.clone();
        match write(&mut staged) {
            Ok(()) => {
                *state = staged;
                Ok(())
            }
            Err(error) => {
                if matches!(error, StoreError::Corrupt { .. }) {
                    self.reader.store.corrupt.store(true, Ordering::Release);
                }
                Err(error)
            }
        }
    }
}

impl CheckoutWriter for State {
    fn reference(
        &mut self,
        checkout: &Checkout,
        files: &[FileReference],
    ) -> Result<(), StoreError> {
        for file in files {
            self.references
                .insert((checkout.id(), file.identity), file.content);
        }
        Ok(())
    }
    fn holders(&self, file: &FileReference) -> Result<FxHashSet<CheckoutId>, StoreError> {
        Ok(self
            .references
            .iter()
            .filter_map(|(&(checkout, identity), &content)| {
                (identity == file.identity && content == file.content).then_some(checkout)
            })
            .collect())
    }
    fn put_raw(&mut self, table: Table, key: &[u8], bytes: &[u8]) -> Result<(), StoreError> {
        self.values.insert((table, key.to_vec()), bytes.to_vec());
        Ok(())
    }
    fn update_raw(
        &mut self,
        table: Table,
        key: &[u8],
        combine: &mut dyn FnMut(Option<&[u8]>) -> Result<Vec<u8>, StoreError>,
    ) -> Result<(), StoreError> {
        let key = (table, key.to_vec());
        let value = combine(self.values.get(&key).map(Vec::as_slice))?;
        self.values.insert(key, value);
        Ok(())
    }
}
