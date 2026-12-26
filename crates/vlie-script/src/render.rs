// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A script's result as JSON (REQ-0785, REQ-0787).

use std::sync::Arc;

use starlark::values::dict::DictRef;
use starlark::values::list::ListRef;
use starlark::values::structs::StructRef;
use starlark::values::tuple::TupleRef;
use starlark::values::{Heap, Value, ValueLike};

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
/// refusal names the whole size.
struct Output<'a, 'v> {
    run: &'a Run,
    /// Where a host value's attributes are made.
    heap: Heap<'v>,
    text: String,
    chars: usize,
    values: u64,
    /// The diagnostics written so far, until the bound, with whether each
    /// already carries its validated `fixes`.
    diagnostics: Vec<(Arc<serde_json::Value>, bool)>,
}

impl<'v> Output<'_, 'v> {
    fn push(&mut self, part: &str) {
        self.chars += part.chars().count();
        if self.chars <= MAX_RESULT_CHARS {
            self.text.push_str(part);
        }
    }

    fn string(&mut self, text: &str) -> Result<(), ScriptError> {
        let quoted = serde_json::to_string(text).map_err(unrenderable)?;
        self.push(&quoted);
        Ok(())
    }

    /// Writes `open`, each of `items` and `close`.
    fn sequence<T>(
        &mut self,
        brackets: [&str; 2],
        items: impl Iterator<Item = T>,
        mut item: impl FnMut(&mut Self, T) -> Result<(), ScriptError>,
    ) -> Result<(), ScriptError> {
        self.push(brackets[0]);
        for (at, next) in items.enumerate() {
            if at > 0 {
                self.push(",");
            }
            item(self, next)?;
        }
        self.push(brackets[1]);
        Ok(())
    }

    fn fields(
        &mut self,
        fields: impl Iterator<Item = (String, Value<'v>)>,
        depth: usize,
    ) -> Result<(), ScriptError> {
        self.sequence(["{", "}"], fields, |out, (name, value)| {
            out.string(&name)?;
            out.push(":");
            out.value(value, depth + 1)
        })
    }

    /// Writes the attributes of a host value that say what it is.
    fn summary(
        &mut self,
        value: Value<'v>,
        names: &[&str],
        depth: usize,
    ) -> Result<(), ScriptError> {
        let mut fields = Vec::with_capacity(names.len());
        for &name in names {
            let field = value.get_attr(name, self.heap).map_err(unrenderable)?;
            fields.push((name.to_owned(), field.unwrap_or_else(Value::new_none)));
        }
        self.fields(fields.into_iter(), depth)
    }

    fn value(&mut self, value: Value<'v>, depth: usize) -> Result<(), ScriptError> {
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
            self.push("null");
        } else if let Some(flag) = value.unpack_bool() {
            self.push(if flag { "true" } else { "false" });
        } else if let Some(text) = value.unpack_str() {
            self.string(text)?;
        } else if let Some(items) = ListRef::from_value(value) {
            self.items(items.content(), depth)?;
        } else if let Some(items) = TupleRef::from_value(value) {
            self.items(items.content(), depth)?;
        } else if let Some(fields) = StructRef::from_value(value) {
            let fields = fields
                .iter()
                .map(|(name, value)| (name.as_str().to_owned(), value));
            self.fields(fields, depth)?;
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
            self.fields(fields.into_iter(), depth)?;
        } else {
            self.other(value, depth)?;
        }
        Ok(())
    }

    fn items(&mut self, items: &[Value<'v>], depth: usize) -> Result<(), ScriptError> {
        self.sequence(["[", "]"], items.iter(), |out, item| {
            out.value(*item, depth + 1)
        })
    }

    /// A number or a host value.
    fn other(&mut self, value: Value<'v>, depth: usize) -> Result<(), ScriptError> {
        match value.get_type() {
            "int" => {
                self.push(&value.to_str());
                return Ok(());
            }
            "float" => {
                let number = value.to_json_value().map_err(unrenderable)?;
                if number.is_number() {
                    self.push(&number.to_string());
                    return Ok(());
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
