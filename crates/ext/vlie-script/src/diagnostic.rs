// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A diagnostic as a script reads it: the command line's JSON object.

use crate::api::{Type, field, record, sometimes};
use std::sync::Arc;

use allocative::Allocative;
use serde_json::Value as Json;
use starlark::any::ProvidesStaticType;
use starlark::starlark_simple_value;
use starlark::values::{Heap, NoSerialize, StarlarkValue, Value, ValueLike, starlark_value};
use vlie_core::FileId;
use vlie_salsa::{Db as _, VlieDatabase};

use crate::json;
use crate::run::{Run, refuse};
use crate::snapshot::CodeActionMode;

/// The field [`CodeActionMode::Omit`] leaves empty, so a script reads it with
/// `file.code_actions` alone.
const FIXES: &str = "codeActions";

/// One diagnostic of one run.
#[derive(Debug, ProvidesStaticType, NoSerialize, Allocative)]
pub(crate) struct DiagnosticValue {
    #[allocative(skip)]
    object: Arc<Json>,
    /// Whether `object` already includes its validated `codeActions` (for example,
    /// from an isolated overlay check).
    complete: bool,
}
starlark_simple_value!(DiagnosticValue);

impl std::fmt::Display for DiagnosticValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = |field: &str| self.object[field].as_str().unwrap_or_default();
        write!(f, "<diagnostic {} in {}>", text("code"), text("file"))
    }
}

impl DiagnosticValue {
    pub(crate) fn new(object: Json) -> DiagnosticValue {
        DiagnosticValue {
            object: Arc::new(object),
            complete: false,
        }
    }

    pub(crate) fn new_complete(object: Json) -> DiagnosticValue {
        DiagnosticValue {
            object: Arc::new(object),
            complete: true,
        }
    }

    /// The object, its unfilled `codeActions` included.
    pub(crate) fn object(&self) -> &Arc<Json> {
        &self.object
    }

    /// Whether [`Self::object`] already carries its validated `codeActions`.
    pub(crate) fn is_complete(&self) -> bool {
        self.complete
    }

    /// Its fields in the order a result gives them.
    pub(crate) fn fields(&self) -> Vec<&str> {
        let fields = self.object.as_object().into_iter().flat_map(|o| o.keys());
        let mut names: Vec<&str> = fields.map(String::as_str).collect();
        names.retain(|&name| name != FIXES);
        names.sort_by_key(|name| json::rank(name));
        names
    }

    /// The diagnostic a script passes back to the file at `path`.
    pub(crate) fn unpack(value: Value<'_>, path: &str) -> starlark::Result<Id> {
        let id = value
            .downcast_ref::<DiagnosticValue>()
            .and_then(|diagnostic| Id::of(&diagnostic.object))
            .ok_or_else(|| {
                refuse(format!(
                    "expected one of the file's diagnostics, not `{}`",
                    value.get_type()
                ))
            })?;
        if id.file == path {
            Ok(id)
        } else {
            Err(refuse(format!(
                "the diagnostic is in {}, not in {path}",
                id.file
            )))
        }
    }
}

#[starlark_value(type = "diagnostic")]
impl<'v> StarlarkValue<'v> for DiagnosticValue {
    fn get_attr(&self, name: &str, heap: Heap<'v>) -> Option<Value<'v>> {
        let field = self.object.get(name).filter(|_| name != FIXES)?;
        Some(json::value(heap, field))
    }

    fn dir_attr(&self) -> Vec<String> {
        self.fields().into_iter().map(str::to_owned).collect()
    }

    fn equals(&self, other: Value<'v>) -> starlark::Result<bool> {
        Ok(other
            .downcast_ref::<DiagnosticValue>()
            .is_some_and(
                |other| match (Id::of(&self.object), Id::of(&other.object)) {
                    (Some(left), Some(right)) => left == right,
                    _ => self.object == other.object,
                },
            ))
    }
}

/// What tells one diagnostic of a workspace from another.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Id {
    file: String,
    code: String,
    message: String,
    range: [i64; 4],
}

impl Id {
    pub(crate) fn of(object: &Json) -> Option<Id> {
        let text = |field: &str| object[field].as_str().map(str::to_owned);
        let number = |end: &str, part: &str| object["range"][end][part].as_i64();
        Some(Id {
            file: text("file")?,
            code: text("code")?,
            message: text("message")?,
            range: [
                number("start", "line")?,
                number("start", "character")?,
                number("end", "line")?,
                number("end", "character")?,
            ],
        })
    }
}

/// The diagnostics `held` with their fixes, each once and in order, as
/// `vlie check --format json` prints them (REQ-0746).
pub(crate) fn complete(run: &Run, held: &[(Arc<Json>, bool)]) -> starlark::Result<Vec<Json>> {
    let mut kept: Vec<(Option<Id>, &Arc<Json>, bool)> = Vec::new();
    let mut seen_ids: rustc_hash::FxHashMap<Id, usize> = rustc_hash::FxHashMap::default();
    for (object, already_complete) in held {
        if let Some(id) = Id::of(object) {
            if let Some(&index) = seen_ids.get(&id) {
                if *already_complete && !kept[index].2 {
                    kept[index].1 = object;
                    kept[index].2 = true;
                }
            } else {
                seen_ids.insert(id.clone(), kept.len());
                kept.push((Some(id), object, *already_complete));
            }
        } else if !kept
            .iter()
            .any(|(other, same, _)| other.is_none() && *same == object)
        {
            kept.push((None, object, *already_complete));
        }
    }
    if kept.is_empty() {
        return Ok(Vec::new());
    }
    let incomplete: Vec<(Option<Id>, &Arc<Json>)> = kept
        .iter()
        .filter(|(_, _, already_complete)| !already_complete)
        .map(|(id, object, _)| (id.clone(), *object))
        .collect();
    let mut whole: rustc_hash::FxHashMap<Id, Json> = if incomplete.is_empty() {
        rustc_hash::FxHashMap::default()
    } else {
        run.charge("workspace.diagnostics")?;
        let found = run.analyze_selected(CodeActionMode::Include, |db, _| {
            let files = files_of(run, db, &incomplete);
            (!files.is_empty()).then_some(files)
        })?;
        found
            .unwrap_or_default()
            .into_iter()
            .filter_map(|object| Some((Id::of(&object)?, object)))
            .collect()
    };
    run.charge_items(kept.len() as u64);
    Ok(kept
        .into_iter()
        .map(|(id, object, already_complete)| {
            if already_complete {
                Json::clone(object)
            } else {
                // A diagnostic of no source file has no fix either.
                id.and_then(|id| whole.remove(&id))
                    .unwrap_or_else(|| Json::clone(object))
            }
        })
        .collect())
}

/// The workspace files `kept` names, in path order.
fn files_of(run: &Run, db: &VlieDatabase, kept: &[(Option<Id>, &Arc<Json>)]) -> Vec<FileId> {
    let paths: std::collections::BTreeSet<&str> = kept
        .iter()
        .filter_map(|(id, _)| Some(id.as_ref()?.file.as_str()))
        .collect();
    let mut found: Vec<(&str, FileId)> = db
        .workspace()
        .into_iter()
        .flat_map(|workspace| workspace.files(db).iter().copied())
        .filter(|&id| vlie_salsa::declaring_file(db, id) == id)
        .filter_map(|id| Some((run.shown_path(db.lookup_file(id)?.path(db)), id)))
        .filter(|(path, _)| paths.contains(path))
        .collect();
    found.sort_unstable();
    found.into_iter().map(|(_, id)| id).collect()
}

/// The declaration of `Diagnostic`.
pub(crate) const DIAGNOSTIC: Type = Type {
    name: "Diagnostic",
    doc: "A diagnostic of `vlie check`; see `file.code_actions`.",
    example: "workspace.diagnostics().items[0]",
    base: None,
    fields: &[
        field("file", "str", "The workspace path."),
        field("range", "Range", "Where it is, in UTF-16 units from 0."),
        field(
            "severity",
            "str",
            "`error`, `warning`, `information` or `hint`.",
        ),
        field("code", "str", "The diagnostic code."),
        field("message", "str", "The message."),
        sometimes("tags", "list[str]", "`unnecessary` or `deprecated`."),
        sometimes(
            "relatedInformation",
            "list[RelatedInformation]",
            "Other places that explain it.",
        ),
        sometimes("rule", "str | None", "The javac lint category."),
        sometimes(
            "reportedAt",
            "Position",
            "Where javac reports it, when that isn't the start.",
        ),
        sometimes(
            "module",
            "str",
            "The build module, for one of a whole compilation.",
        ),
    ],
    methods: &[],
};

/// The declaration of `RelatedInformation`.
pub(crate) const RELATED: Type = record(
    "RelatedInformation",
    "Another place a diagnostic names.",
    "workspace.diagnostics().items[0].relatedInformation[0]",
    &[
        field("file", "str", "The workspace path."),
        field("range", "Range", "Where it is."),
        field("message", "str", "What is there."),
    ],
);
