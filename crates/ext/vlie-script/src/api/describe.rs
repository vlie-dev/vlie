// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What `api` answers at each of its levels, as data a script can filter.

use vlie_core::closest_name;
use vlie_extension_abi::SCRIPT_API_VERSION;
use vlie_extension_starlark::args::{ArgDecl, ArgType, ArgValue};

use super::{BUILTINS, Field, MODES, Method, Param, Pass, TYPES, Type, type_named};
use crate::snapshot::{PackagedScriptInfo, PackagedScripts};

/// The most characters the members of an area, a script or a search render
/// to, less room for the entry's other keys.
const LIST_CHARS: usize = 5_400;

/// The same for the values of one argument, whose entry is held to 3,000.
const VALUES_CHARS: usize = 2_000;

/// The most characters of a packaged script's description or default in a
/// listing, before JSON escapes them.
const LINE_CHARS: usize = 100;

/// The name of the area of packaged scripts.
const SCRIPTS: &str = "scripts";

/// A value `api` answers with. A dictionary keeps the order it was built in.
#[derive(Clone, Debug)]
pub(crate) enum Doc {
    None,
    Bool(bool),
    Float(f64),
    Text(String),
    List(Vec<Doc>),
    Map(Vec<(String, Doc)>),
}

impl Doc {
    fn text(text: impl Into<String>) -> Doc {
        Doc::Text(text.into())
    }

    fn map<K: Into<String>>(entries: impl IntoIterator<Item = (K, Doc)>) -> Doc {
        let entries = entries.into_iter();
        Doc::Map(entries.map(|(key, value)| (key.into(), value)).collect())
    }

    fn strings(items: &[&str]) -> Doc {
        Doc::List(items.iter().map(|&item| Doc::text(item)).collect())
    }

    /// The value as the compact JSON a result writes.
    pub(crate) fn json(&self) -> String {
        match self {
            Doc::None => "null".to_owned(),
            Doc::Bool(flag) => flag.to_string(),
            Doc::Float(number) => number.to_string(),
            Doc::Text(text) => serde_json::Value::from(text.as_str()).to_string(),
            // The nesting is that of the levels above, a few deep.
            Doc::List(items) => {
                let items: Vec<String> = items.iter().map(Doc::json).collect();
                format!("[{}]", items.join(","))
            }
            Doc::Map(entries) => {
                let entries: Vec<String> = entries
                    .iter()
                    .map(|(key, value)| {
                        let key = serde_json::Value::from(key.as_str());
                        format!("{key}:{}", value.json())
                    })
                    .collect();
                format!("{{{}}}", entries.join(","))
            }
        }
    }
}

/// The areas and the main value types, one line each.
pub(crate) fn overview() -> Doc {
    let areas = TYPES
        .iter()
        .take_while(|ty| ty.name != "ClassDecl")
        .map(|ty| (ty.name, Doc::text(ty.doc)))
        .chain([(SCRIPTS, Doc::text("Packaged scripts and their arguments."))]);
    let types = TYPES
        .iter()
        .skip_while(|ty| ty.name != "ClassDecl")
        .map(|ty| (ty.name, Doc::text(ty.doc)));
    Doc::map([
        (
            "about",
            Doc::text(format!(
                "Vlie script API {SCRIPT_API_VERSION}. api(name) describes names, \
                 api(value) types, api(search = \"word\") searches."
            )),
        ),
        ("areas", Doc::map(areas)),
        ("types", Doc::map(types)),
    ])
}

/// What `name` names, or why it names nothing. A name may end in `:N`, which
/// starts a long list at its `N`th item.
pub(crate) fn named(name: &str, scripts: &PackagedScripts) -> Result<Doc, String> {
    let name = name.trim();
    let (name, from) = name
        .rsplit_once(':')
        .and_then(|(head, from)| {
            let paginated = head == SCRIPTS
                || head
                    .strip_prefix(SCRIPTS)
                    .is_some_and(|rest| rest.starts_with('.'));
            if !paginated {
                return None;
            }
            Some((head, from.parse::<usize>().ok()?))
        })
        .unwrap_or((name, 0));
    if name == SCRIPTS {
        return Ok(script_list(scripts, from));
    }
    if let Some(path) = name
        .strip_prefix(SCRIPTS)
        .and_then(|rest| rest.strip_prefix('.'))
    {
        return script_path(scripts, path, from);
    }
    if let Some(found) = of_expression(name) {
        return Ok(found);
    }
    if let Some((owner, member)) = name.rsplit_once('.') {
        let Some(ty) = type_named(owner) else {
            return Err(unknown(owner, TYPES.iter().map(|ty| ty.name)));
        };
        if let Some(method) = ty.method(member) {
            return Ok(method_entry(ty, method));
        }
        if let Some(field) = ty.all_fields().iter().find(|field| field.name == member) {
            return Ok(field_entry(ty, field));
        }
        let members = member_names(ty);
        let qualified: Vec<String> = members.iter().map(|m| format!("{}.{m}", ty.name)).collect();
        return Err(format!(
            "{}; see api(\"{}\")",
            unknown(name, qualified.iter().map(String::as_str)),
            ty.name
        ));
    }
    // A call with no object answers by its own name.
    let global = type_named(super::GLOBAL_AREA);
    if let Some((ty, method)) = global.and_then(|ty| Some((ty, ty.method(name)?))) {
        return Ok(method_entry(ty, method));
    }
    let known = TYPES.iter().map(|ty| ty.name).chain([SCRIPTS]);
    Err(format!("{}; see api()", unknown(name, known)))
}

/// A packaged script, `<script>`, or one of its arguments, `<script>.<arg>`.
fn script_path(scripts: &PackagedScripts, path: &str, from: usize) -> Result<Doc, String> {
    let (script, argument) = match path.split_once('.') {
        Some((script, argument)) => (script, Some(argument)),
        None => (path, None),
    };
    let Some(script) = scripts.iter().find(|known| known.name == script) else {
        let known: Vec<String> = scripts
            .iter()
            .map(|s| format!("scripts.{}", s.name))
            .collect();
        let name = format!("scripts.{script}");
        return Err(unknown(&name, known.iter().map(String::as_str)));
    };
    let Some(argument) = argument else {
        return Ok(script_entry(script));
    };
    let args = script.args.args();
    let Some(at) = args.iter().position(|decl| decl.name() == argument) else {
        let known: Vec<String> = args
            .iter()
            .map(|decl| argument_name(script, decl))
            .collect();
        let name = format!("scripts.{path}");
        return Err(format!(
            "{}; see api(\"scripts.{}\")",
            unknown(&name, known.iter().map(String::as_str)),
            script.name
        ));
    };
    Ok(argument_entry(script, at, from))
}

/// The description of a value by the type expression `value::type_of` gives
/// it, which for a list says what it holds.
pub(crate) fn of_value(expression: &str, scripts: &PackagedScripts) -> Result<Doc, String> {
    let items = expression
        .strip_prefix("list[")
        .and_then(|rest| rest.strip_suffix(']'));
    match items {
        Some(items) => Ok(Doc::map([
            ("name", Doc::text(expression)),
            ("doc", Doc::text("A Starlark list.")),
            ("items", Doc::text(items)),
        ])),
        None => named(expression, scripts),
    }
}

/// The first top-level union alternative that isn't `None`, ignoring `|` inside
/// `[...]` so expressions such as `list[int | None]` stay whole.
fn first_non_none(expression: &str) -> Option<&str> {
    let mut depth = 0usize;
    let mut start = 0usize;
    let mut first = None;
    for (idx, byte) in expression.bytes().enumerate() {
        match byte {
            b'[' => depth += 1,
            b']' => depth = depth.saturating_sub(1),
            b'|' if depth == 0 => {
                let part = expression[start..idx].trim();
                if part != "None" && !part.is_empty() {
                    return Some(part);
                }
                first.get_or_insert(part);
                start = idx + 1;
            }
            _ => {}
        }
    }
    let last = expression[start..].trim();
    if last != "None" && !last.is_empty() {
        Some(last)
    } else {
        first
            .filter(|s| !s.is_empty())
            .or((!last.is_empty()).then_some(last))
    }
}

/// What a type expression such as `list[TypeRef] | None` names: its one
/// type that isn't `None`, or the element of its list.
fn of_expression(expression: &str) -> Option<Doc> {
    let mut name = first_non_none(expression)?;
    while let Some(element) = name
        .strip_prefix("list[")
        .and_then(|rest| rest.strip_suffix(']'))
    {
        name = first_non_none(element)?;
    }
    if let Some(element) = name
        .strip_prefix("Page[")
        .and_then(|rest| rest.strip_suffix(']'))
    {
        return Some(page_of(element));
    }
    if let Some(ty) = type_named(name) {
        return Some(type_entry(ty));
    }
    let (name, doc) = BUILTINS.iter().find(|(known, _)| *known == name)?;
    Some(Doc::map([
        ("name", Doc::text(*name)),
        ("doc", Doc::text(*doc)),
    ]))
}

fn page_of(element: &str) -> Doc {
    let page = &crate::paged::PAGE;
    let fields = page.fields.iter().map(|field| {
        let ty = field.ty.replace("any", element);
        (field.name, Doc::text(ty))
    });
    Doc::map([
        ("name", Doc::text(format!("{}[{element}]", page.name))),
        ("doc", Doc::text(page.doc)),
        ("fields", Doc::map(fields)),
    ])
}

/// The parameters as Python writes them: `/` ends those given by place alone
/// and `*` starts those given by name alone.
fn params_text(params: &[Param]) -> String {
    let mut out = Vec::new();
    let mut previous = None;
    for p in params {
        if previous == Some(Pass::Positional) && p.passed != Pass::Positional {
            out.push("/".to_owned());
        }
        if p.passed == Pass::Named && previous != Some(Pass::Named) {
            out.push("*".to_owned());
        }
        previous = Some(p.passed);
        out.push(match p.default {
            Some(default) => format!("{}: {} = {default}", p.name, p.ty),
            None => format!("{}: {}", p.name, p.ty),
        });
    }
    if previous == Some(Pass::Positional) {
        out.push("/".to_owned());
    }
    format!("({})", out.join(", "))
}

/// `name(params) -> returns`, as a script would write a declaration.
pub(crate) fn signature(method: &Method) -> String {
    format!(
        "{}{} -> {}",
        method.name,
        params_text(method.params),
        method.returns
    )
}

fn member_names(ty: &Type) -> Vec<&'static str> {
    let fields = ty.all_fields().into_iter().map(|field| field.name);
    fields
        .chain(ty.all_methods().map(|method| method.name))
        .collect()
}

/// The fields and calls of `ty`. A type with no field is an area of calls,
/// whose lines say what each call gives.
fn type_entry(ty: &Type) -> Doc {
    let mut entry = vec![("name", Doc::text(ty.name)), ("doc", Doc::text(ty.doc))];
    if let Some(base) = ty.base {
        entry.push(("base", Doc::text(base.name)));
    }
    if ty.name == crate::declaration::schema::DECLARATION.name {
        let kinds = TYPES
            .iter()
            .filter(|kind| kind.base.is_some_and(|base| base.name == ty.name));
        entry.push((
            "kinds",
            Doc::List(kinds.map(|k| Doc::text(k.name)).collect()),
        ));
    }
    if !ty.example.is_empty() {
        entry.push(("example", Doc::text(ty.example)));
    }
    let fields = ty.all_fields();
    if !fields.is_empty() {
        let fields = fields.iter().map(|f| (f.name, Doc::text(f.ty)));
        entry.push(("fields", Doc::map(fields)));
    }
    // A base's calls are listed with their signatures alone.
    let inherited = ty.base.is_some();
    let methods: Vec<(&str, Doc)> = ty
        .all_methods()
        .map(|method| {
            let line = if inherited {
                signature(method)
            } else {
                format!("{}: {}", signature(method), method.doc)
            };
            (method.name, Doc::text(line))
        })
        .collect();
    if !methods.is_empty() {
        entry.push(("methods", Doc::map(methods)));
    }
    Doc::map(entry)
}

fn method_entry(ty: &Type, method: &Method) -> Doc {
    let params = method.params.iter().map(|p| {
        Doc::map([
            ("name", Doc::text(p.name)),
            ("type", Doc::text(p.ty)),
            ("default", p.default.map_or(Doc::None, Doc::text)),
            (
                "passed",
                Doc::text(match p.passed {
                    Pass::Positional => "by position",
                    Pass::Either => "by position or name",
                    Pass::Named => "by name",
                }),
            ),
            ("doc", Doc::text(p.doc)),
        ])
    });
    let name = if ty.name == super::GLOBAL_AREA {
        method.name.to_owned()
    } else {
        format!("{}.{}", ty.name, method.name)
    };
    Doc::map([
        ("name", Doc::text(name)),
        ("signature", Doc::text(signature(method))),
        ("doc", Doc::text(method.doc)),
        ("params", Doc::List(params.collect())),
        ("returns", Doc::text(method.returns)),
        ("errors", Doc::strings(method.errors)),
        ("limits", Doc::text(method.limits)),
        ("stability", Doc::text(method.stability.as_str())),
        (
            "modes",
            Doc::strings(if matches!(ty.name, "tx" | "edits") {
                &MODES[1..]
            } else {
                MODES
            }),
        ),
        ("example", Doc::text(method.example)),
    ])
}

/// The expression that reads `field`.
fn field_example(ty: &Type, field: &Field) -> String {
    if field.example.is_empty() {
        format!("{}.{}", ty.example, field.name)
    } else {
        field.example.to_owned()
    }
}

fn field_entry(ty: &Type, field: &Field) -> Doc {
    Doc::map([
        ("name", Doc::text(format!("{}.{}", ty.name, field.name))),
        ("type", Doc::text(field.ty)),
        ("doc", Doc::text(field.doc)),
        ("always", Doc::Bool(!field.optional)),
        ("stability", Doc::text("stable")),
        ("modes", Doc::strings(MODES)),
        ("example", Doc::text(field_example(ty, field))),
    ])
}

/// The first of `items` whose JSON, with its key and punctuation, renders to
/// at most `chars` characters.
fn fit<T>(
    items: impl IntoIterator<Item = T>,
    chars: usize,
    rendered: impl Fn(&T) -> usize,
) -> Vec<T> {
    let mut spent = 0;
    items
        .into_iter()
        .take_while(|item| {
            spent += rendered(item) + 2;
            spent <= chars
        })
        .collect()
}

fn entry_chars((key, value): &(String, Doc)) -> usize {
    let key = serde_json::Value::from(key.as_str()).to_string();
    key.chars().count() + value.json().chars().count()
}

/// The members that fit, and how many are left out.
fn bounded(entries: Vec<(String, Doc)>) -> (Doc, usize) {
    let total = entries.len();
    let kept = fit(entries, LIST_CHARS, entry_chars);
    let omitted = total - kept.len();
    (Doc::Map(kept), omitted)
}

/// `text` cut to `chars` characters, marked when it is.
fn cut(text: &str, chars: usize) -> String {
    match text.char_indices().nth(chars) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_owned(),
    }
}

fn script_line(script: &PackagedScriptInfo) -> (String, Doc) {
    (
        format!("scripts.{}", script.name),
        Doc::text(cut(&script.description, LINE_CHARS)),
    )
}

fn script_list(scripts: &[PackagedScriptInfo], from: usize) -> Doc {
    let (members, omitted) = bounded(scripts.iter().skip(from).map(script_line).collect());
    let kept = scripts.len().saturating_sub(from).saturating_sub(omitted);
    let mut entry = vec![
        ("name", Doc::text(SCRIPTS)),
        (
            "doc",
            Doc::text(
                "Packaged scripts: run one with `vlie run <name>` or the `name` of `vlie_eval`. \
                 A workspace's own are listed once it is trusted.",
            ),
        ),
        ("members", members),
    ];
    if omitted > 0 && kept > 0 {
        let next = from + kept;
        entry.push(("next", Doc::text(format!("{SCRIPTS}:{next}"))));
    }
    Doc::map(entry)
}

fn default_text(value: &ArgValue) -> String {
    match value {
        ArgValue::Str(text) => serde_json::Value::from(text.as_str()).to_string(),
        ArgValue::Int(number) => number.to_string(),
        ArgValue::Bool(true) => "True".to_owned(),
        ArgValue::Bool(false) => "False".to_owned(),
        ArgValue::List(items) => {
            let items: Vec<serde_json::Value> =
                items.iter().map(|item| item.as_str().into()).collect();
            serde_json::Value::from(items).to_string()
        }
    }
}

/// The type of the value a caller gives for an argument of type `ty`.
fn value_type(ty: &ArgType) -> &'static str {
    match ty {
        ArgType::String | ArgType::Enum(_) | ArgType::Path | ArgType::Target => "str",
        ArgType::Int => "int",
        ArgType::Bool => "bool",
        ArgType::List => "list[str]",
    }
}

fn argument_name(script: &PackagedScriptInfo, decl: &ArgDecl) -> String {
    format!("scripts.{}.{}", script.name, decl.name())
}

/// What a script's listing says of one argument: its two types and default.
fn argument_line(decl: &ArgDecl) -> (String, Doc) {
    let mut entry = vec![
        (
            "type",
            Doc::text(format!(
                "{}.{}",
                crate::arguments::ARG.name,
                decl.ty().as_str()
            )),
        ),
        ("value", Doc::text(value_type(decl.ty()))),
    ];
    let default = decl.default_value().map_or(Doc::None, |value| {
        Doc::text(cut(&default_text(value), LINE_CHARS))
    });
    entry.push(("default", default));
    entry.push(("doc", Doc::text(cut(decl.description(), LINE_CHARS))));
    (decl.name().to_owned(), Doc::map(entry))
}

fn script_entry(script: &PackagedScriptInfo) -> Doc {
    let args = script.args.args();
    let (kept, omitted) = bounded(args.iter().map(argument_line).collect());
    let mut entry = vec![
        ("name", Doc::text(format!("scripts.{}", script.name))),
        ("doc", Doc::text(cut(&script.description, LINE_CHARS))),
        ("args", kept),
    ];
    // Each argument names the one after it, so every one is reached.
    if omitted > 0
        && let Some(next) = args.get(args.len() - omitted)
    {
        entry.push(("next", Doc::text(argument_name(script, next))));
    }
    Doc::map(entry)
}

/// One argument in full, with its values from the `from`th.
fn argument_entry(script: &PackagedScriptInfo, at: usize, from: usize) -> Doc {
    let args = script.args.args();
    let Some(decl) = args.get(at) else {
        return Doc::None;
    };
    let name = argument_name(script, decl);
    let (_, line) = argument_line(decl);
    let mut entry = vec![("name".to_owned(), Doc::text(name.clone()))];
    if let Doc::Map(line) = line {
        entry.extend(line);
    }
    if let ArgType::Enum(values) = decl.ty() {
        let rest = values.iter().skip(from);
        let kept = fit(
            rest.map(|value| Doc::text(value.as_str())),
            VALUES_CHARS,
            |value| value.json().chars().count(),
        );
        let next = from + kept.len();
        entry.push(("values".to_owned(), Doc::List(kept)));
        if next < values.len() && next > from {
            entry.push(("more".to_owned(), Doc::text(format!("{name}:{next}"))));
        }
    }
    if let Some(next) = args.get(at + 1) {
        entry.push(("next".to_owned(), Doc::text(argument_name(script, next))));
    }
    Doc::Map(entry)
}

/// The types, calls, fields and scripts ranked by their names and descriptions.
pub(crate) fn search(word: &str, scripts: &PackagedScripts) -> Doc {
    let mut entries = Vec::new();
    for ty in TYPES {
        entries.push((ty.name.to_owned(), ty.doc));
        let calls = ty.methods.iter().map(|m| (m.name, m.doc));
        for (member, doc) in calls.chain(ty.fields.iter().map(|f| (f.name, f.doc))) {
            entries.push((format!("{}.{member}", ty.name), doc));
        }
    }
    for script in scripts.iter() {
        entries.push((
            format!("scripts.{}", script.name),
            script.description.as_str(),
        ));
    }
    let index = crate::rank::Index::new(entries.iter().map(|(name, doc)| crate::rank::Entry {
        name,
        context: "",
        title: name,
        body: doc,
    }));
    let found = index
        .search(word)
        .into_iter()
        .map(|(at, _)| {
            let (name, doc) = &entries[at];
            (name.to_owned(), Doc::text(cut(doc, LINE_CHARS)))
        })
        .collect();
    let (members, omitted) = bounded(found);
    let mut entry = vec![
        ("search", Doc::text(cut(word, LINE_CHARS))),
        ("members", members),
    ];
    if omitted > 0 {
        entry.push(("omitted", Doc::text(format!("{omitted} more matches"))));
    }
    Doc::map(entry)
}

/// That `name` names nothing, with the closest of `known`.
fn unknown<'a>(name: &str, known: impl Iterator<Item = &'a str>) -> String {
    let name = cut(name, LINE_CHARS);
    match closest_name(&name, known) {
        Some(closest) => format!("`{name}` names nothing; the closest is api(\"{closest}\")"),
        None => format!("`{name}` names nothing"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_extension_starlark::args::ArgSchema;

    fn script_info(name: &str, description: &str) -> PackagedScriptInfo {
        PackagedScriptInfo {
            name: name.into(),
            description: description.to_owned(),
            args: ArgSchema::default(),
        }
    }

    #[test]
    fn script_list_paging_handles_past_end_and_oversized_single_entry() {
        let scripts = vec![script_info("a", "First."), script_info("b", "Second.")];
        let past_end = script_list(&scripts, 5).json();
        let past_end: serde_json::Value = serde_json::from_str(&past_end).unwrap();
        assert_eq!(past_end["members"], serde_json::json!({}));
        assert!(past_end.get("next").is_none());

        // An entry whose name alone exceeds `LIST_CHARS` yields 0 kept items
        // and must NOT emit a self-referencing `next: "scripts:0"`.
        let huge_name = "x".repeat(LIST_CHARS + 10);
        let huge = vec![script_info(&huge_name, "Huge.")];
        let page = script_list(&huge, 0).json();
        let page: serde_json::Value = serde_json::from_str(&page).unwrap();
        assert_eq!(page["members"], serde_json::json!({}));
        assert!(
            page.get("next").is_none(),
            "must not emit stalled next: {page}"
        );

        // `named` accepts `:N` pagination on `scripts` and rejects it on unrelated names.
        let packaged = crate::packaged_scripts(move || scripts);
        let second = named("scripts:1", &packaged).unwrap().json();
        let second: serde_json::Value = serde_json::from_str(&second).unwrap();
        assert_eq!(
            second["members"],
            serde_json::json!({ "scripts.b": "Second." })
        );
        assert!(named("workspace:1", &packaged).is_err());
    }
}
