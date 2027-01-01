// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A script's result as JSON (REQ-0785, REQ-0787).

use std::sync::Arc;

use rustc_hash::FxHashMap;
use starlark::values::dict::DictRef;
use starlark::values::list::ListRef;
use starlark::values::structs::StructRef;
use starlark::values::tuple::TupleRef;
use starlark::values::{Heap, Value, ValueIdentity, ValueLike};

use crate::declaration::DeclarationValue;
use crate::diagnostic::DiagnosticValue;
use crate::error::ScriptError;
use crate::file::FileValue;
use crate::limits::MAX_RESULT_CHARS;
use crate::run::Run;
use crate::syntax::NodeValue;

/// The deepest result written. A list can hold itself, so the depth is what
/// ends a cycle.
const MAX_DEPTH: usize = 100;

/// The values written between two looks at whether the run must stop. A
/// result can share one list many times over and be far larger than the
/// heap that holds it.
const STOP_CHECK_INTERVAL: u64 = 4096;

/// Compact JSON that stops growing at the bound but still counts, so a
/// refusal names the whole size. Shared compound values are memoized by
/// identity once past the bound so DAGs report their exact saturating size
/// without exponential expansion.
struct Output<'a, 'v> {
    run: &'a Run,
    /// Where a host value's attributes are made.
    heap: Heap<'v>,
    text: String,
    chars: usize,
    values: u64,
    #[cfg(test)]
    string_scans: usize,
    /// `(rendered_chars, max_subtree_height)` for completed compound values
    /// and expensive shared scalars (strings > 32 bytes, big integers).
    sizes: FxHashMap<ValueIdentity<'v>, (usize, usize)>,
    /// The diagnostics written so far, until the bound, with whether each
    /// already carries its validated `codeActions`.
    diagnostics: Vec<(Arc<serde_json::Value>, bool)>,
}

/// Minimum string byte length worth memoizing by identity.
const MEMO_STRING_MIN_BYTES: usize = 32;

impl<'v> Output<'_, 'v> {
    fn push(&mut self, part: &str) -> usize {
        let len = part.chars().count();
        self.chars = self.chars.saturating_add(len);
        if self.chars <= MAX_RESULT_CHARS {
            self.text.push_str(part);
        }
        len
    }

    fn string(&mut self, text: &str) -> Result<usize, ScriptError> {
        #[cfg(test)]
        {
            self.string_scans += 1;
        }
        // Each UTF-8 char is at most 4 bytes, so `text.len() / 4 + 2` is a
        // sound lower bound on the quoted JSON character count.
        if self.chars > MAX_RESULT_CHARS
            || self.chars.saturating_add(text.len() / 4).saturating_add(2) > MAX_RESULT_CHARS
        {
            let mut count = 2usize; // opening and closing quotes
            for ch in text.chars() {
                count = count.saturating_add(match ch {
                    '"' | '\\' | '\x08' | '\x0c' | '\n' | '\r' | '\t' => 2,
                    c if (c as u32) < 0x20 => 6,
                    _ => 1,
                });
            }
            self.chars = self.chars.saturating_add(count);
            return Ok(count);
        }
        let quoted = serde_json::to_string(text).map_err(unrenderable)?;
        Ok(self.push(&quoted))
    }

    /// Writes `open`, each of `items` and `close`, returning `(chars, height)`.
    fn sequence<T>(
        &mut self,
        brackets: [&str; 2],
        items: impl Iterator<Item = T>,
        mut item: impl FnMut(&mut Self, T) -> Result<(usize, usize), ScriptError>,
    ) -> Result<(usize, usize), ScriptError> {
        let mut size = self.push(brackets[0]);
        let mut max_child_height = 0usize;
        let mut has_items = false;
        for (at, next) in items.enumerate() {
            has_items = true;
            if at > 0 {
                size = size.saturating_add(self.push(","));
            }
            let (child_size, child_height) = item(self, next)?;
            size = size.saturating_add(child_size);
            max_child_height = max_child_height.max(child_height);
        }
        size = size.saturating_add(self.push(brackets[1]));
        let height = if has_items {
            max_child_height.saturating_add(1)
        } else {
            0
        };
        Ok((size, height))
    }

    fn fields(
        &mut self,
        fields: impl Iterator<Item = (String, Value<'v>)>,
        depth: usize,
    ) -> Result<(usize, usize), ScriptError> {
        self.sequence(["{", "}"], fields, |out, (name, value)| {
            let key_size = out.string(&name)?;
            let colon_size = out.push(":");
            let (val_size, val_height) = out.value(value, depth + 1)?;
            Ok((
                key_size.saturating_add(colon_size).saturating_add(val_size),
                val_height,
            ))
        })
    }

    /// Writes the attributes of a host value that say what it is.
    fn summary(
        &mut self,
        value: Value<'v>,
        names: &[&str],
        depth: usize,
    ) -> Result<(usize, usize), ScriptError> {
        let mut fields = Vec::with_capacity(names.len());
        for &name in names {
            let field = value.get_attr(name, self.heap).map_err(unrenderable)?;
            fields.push((name.to_owned(), field.unwrap_or_else(Value::new_none)));
        }
        self.fields(fields.into_iter(), depth)
    }

    fn value(&mut self, value: Value<'v>, depth: usize) -> Result<(usize, usize), ScriptError> {
        self.values += 1;
        if self.values.is_multiple_of(STOP_CHECK_INTERVAL) && self.run.is_stopped() {
            // The run's own reason replaces this one.
            return Err(ScriptError::Cancelled);
        }
        if depth > MAX_DEPTH {
            return Err(ScriptError::Unrenderable(format!(
                "it nests more than {MAX_DEPTH} values deep"
            )));
        }
        if value.is_none() {
            return Ok((self.push("null"), 0));
        }
        if let Some(flag) = value.unpack_bool() {
            return Ok((self.push(if flag { "true" } else { "false" }), 0));
        }
        let id = value.identity();
        if self.chars > MAX_RESULT_CHARS
            && let Some(&(size, height)) = self.sizes.get(&id)
        {
            if depth.saturating_add(height) > MAX_DEPTH {
                return Err(ScriptError::Unrenderable(format!(
                    "it nests more than {MAX_DEPTH} values deep"
                )));
            }
            self.chars = self.chars.saturating_add(size);
            return Ok((size, height));
        }
        if let Some(text) = value.unpack_str() {
            let size = self.string(text)?;
            if text.len() > MEMO_STRING_MIN_BYTES {
                self.sizes.insert(id, (size, 0));
            }
            return Ok((size, 0));
        }
        let measured = if let Some(items) = ListRef::from_value(value) {
            self.items(items.content(), depth)?
        } else if let Some(items) = TupleRef::from_value(value) {
            self.items(items.content(), depth)?
        } else if let Some(fields) = StructRef::from_value(value) {
            let fields = fields
                .iter()
                .map(|(name, value)| (name.as_str().to_owned(), value));
            self.fields(fields, depth)?
        } else if let Some(entries) = DictRef::from_value(value) {
            let mut fields = Vec::with_capacity(entries.len());
            for (key, value) in entries.iter() {
                let Some(key) = key.unpack_str() else {
                    return Err(ScriptError::Unrenderable(format!(
                        "a dict key must be a string, not `{}`",
                        key.get_type()
                    )));
                };
                fields.push((key.to_owned(), value));
            }
            self.fields(fields.into_iter(), depth)?
        } else {
            return self.other(value, depth);
        };
        self.sizes.insert(id, measured);
        Ok(measured)
    }

    fn items(&mut self, items: &[Value<'v>], depth: usize) -> Result<(usize, usize), ScriptError> {
        self.sequence(["[", "]"], items.iter(), |out, item| {
            out.value(*item, depth + 1)
        })
    }

    /// A number or a host value.
    fn other(&mut self, value: Value<'v>, depth: usize) -> Result<(usize, usize), ScriptError> {
        match value.get_type() {
            "int" => {
                let size = self.push(&value.to_str());
                if value.unpack_i32().is_none() {
                    self.sizes.insert(value.identity(), (size, 0));
                }
                return Ok((size, 0));
            }
            "float" => {
                let number = value.to_json_value().map_err(unrenderable)?;
                if number.is_number() {
                    return Ok((self.push(&number.to_string()), 0));
                }
                return Err(ScriptError::Unrenderable(format!(
                    "`{}` has no JSON number",
                    value.to_str()
                )));
            }
            _ => {}
        }
        if let Some(diagnostic) = value.downcast_ref::<DiagnosticValue>() {
            if self.chars <= MAX_RESULT_CHARS {
                self.diagnostics
                    .push((Arc::clone(diagnostic.object()), diagnostic.is_complete()));
            }
            return self.summary(value, &diagnostic.fields(), depth);
        }
        if let Some(declaration) = value.downcast_ref::<DeclarationValue>() {
            let fields = declaration.summary(self.heap).map_err(unrenderable)?;
            let fields = fields.map(|(name, field)| (name.to_owned(), field));
            return self.fields(fields.into_iter(), depth);
        }
        let names: &[&str] = if value.downcast_ref::<FileValue>().is_some() {
            &["path", "language"]
        } else if value
            .downcast_ref::<crate::place::LocationValue>()
            .is_some()
        {
            crate::place::LOCATION_FIELDS
        } else if value.downcast_ref::<NodeValue>().is_some() {
            &["kind", "text", "text_range"]
        } else {
            return Err(ScriptError::Unrenderable(format!(
                "a `{}` has no JSON form",
                value.get_type()
            )));
        };
        self.summary(value, names, depth)
    }
}

fn unrenderable(error: impl std::fmt::Display) -> ScriptError {
    ScriptError::Unrenderable(error.to_string())
}

/// A result as text, and the diagnostics in it.
#[derive(Debug)]
pub(crate) struct Rendered {
    pub(crate) text: String,
    pub(crate) diagnostics: Vec<(Arc<serde_json::Value>, bool)>,
}

/// `value` as compact JSON, its fields in the order the script gave them.
///
/// # Errors
///
/// Returns [`ScriptError::ResultSize`] for a result over the bound and
/// [`ScriptError::Unrenderable`] for a value JSON has no form for.
pub(crate) fn render<'v>(
    run: &Run,
    heap: Heap<'v>,
    value: Value<'v>,
) -> Result<Rendered, ScriptError> {
    let mut out = Output {
        run,
        heap,
        text: String::new(),
        chars: 0,
        values: 0,
        #[cfg(test)]
        string_scans: 0,
        sizes: FxHashMap::default(),
        diagnostics: Vec::new(),
    };
    out.value(value, 0)?;
    if out.chars > MAX_RESULT_CHARS {
        return Err(ScriptError::ResultSize {
            chars: out.chars,
            bound: MAX_RESULT_CHARS,
        });
    }
    Ok(Rendered {
        text: out.text,
        diagnostics: out.diagnostics,
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use starlark::environment::Module;
    use starlark::values::list::AllocList;
    use vlie_core::FileId;
    use vlie_salsa::VlieDatabase;

    use super::*;
    use crate::limits::Limits;
    use crate::snapshot::{Analysis, CodeActionMode, Snapshot};

    struct Noop;
    impl Analysis for Noop {
        fn diagnostics(
            &self,
            _: &VlieDatabase,
            _: &[FileId],
            _: CodeActionMode,
        ) -> Option<Vec<serde_json::Value>> {
            Some(Vec::new())
        }
    }

    #[test]
    fn shared_string_payload_is_scanned_once_with_exact_size() {
        let run = Run::new(
            Snapshot {
                db: VlieDatabase::default(),
                root: "/w".into(),
                analysis: Arc::new(Noop),
                scripts: crate::packaged_scripts(Vec::new),
            },
            vlie_extension_starlark::Stability::Experimental,
            Limits::default(),
            false,
            None,
            None,
        );
        Module::with_temp_heap(|module| {
            let heap = module.heap();
            let big = heap.alloc("x".repeat(1_000_000));
            let list = heap.alloc(AllocList(vec![big; 1_000_000]));
            let mut out = Output {
                run: &run,
                heap,
                text: String::new(),
                chars: 0,
                values: 0,
                string_scans: 0,
                sizes: FxHashMap::default(),
                diagnostics: Vec::new(),
            };
            out.value(list, 0).unwrap();
            assert_eq!(out.chars, 1_000_003_000_001);
            assert_eq!(out.string_scans, 1);
        });
    }
}
