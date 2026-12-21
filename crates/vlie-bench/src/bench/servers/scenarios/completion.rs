// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Groups E and F: completion, signature help and hover (ADR-0488 step 4).
//!
//! Each scenario draws its sites from one category of javac's facts, sends
//! its request at each site in every round, and records the outcome its
//! check gives. The scenarios that need a condition the project's sources
//! don't hold, a typed prefix, a removed import or a missing semicolon,
//! create it through `didChange` and restore the text after.

use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use serde_json::{Value, json};

use super::super::Plan;
use super::super::catalog::{self, Spec};
use super::super::judge;
use super::super::outcome::Outcome;
use super::super::session::{Session, seconds};
use crate::bench::record::Unit;
use crate::facts::check;
use crate::facts::positions::{Category, Expected, Site};
use crate::facts::schema::Pos;

const COMPLETION: &str = "textDocument/completion";
const RESOLVE: &str = "completionItem/resolve";
const SIGNATURE_HELP: &str = "textDocument/signatureHelp";
const HOVER: &str = "textDocument/hover";

/// The pace a person types at, between two keystrokes (RES-1050, E2).
const KEYSTROKE_PACE: Duration = Duration::from_millis(150);

/// E2's figures, one per typed character.
const TYPED_FIGURES: [&str; 3] = [
    "completion at one typed character",
    "completion at two typed characters",
    "completion at three typed characters",
];

/// One scenario: its catalog identifier and its body.
type Scenario = (&'static str, fn(&mut Session<'_>, &Plan, &'static Spec));

const GROUP_E: &[Scenario] = &[
    ("E1", e1_member),
    ("E2", e2_typed_prefix),
    ("E3", e3_static_member),
    ("E4", e4_unqualified),
    ("E5", e5_not_imported),
    ("E6", e6_constructor),
    ("E7", e7_statement_start),
    ("E8", e8_annotation),
    ("E9", e9_javadoc_tag),
    ("E10", e10_lambda_parameter),
    ("E11", e11_generic_chain),
    ("E12", e12_method_reference),
    ("E13", e13_override),
    ("E14", e14_no_completion),
    ("E15", e15_resolve),
    ("E16", e16_largest_list),
    ("E17", e17_broken_code),
];

const GROUP_F: &[Scenario] = &[
    ("F1", f1_signature_help),
    ("F2", f2_active_parameter),
    ("F3", f3_hover_project),
    ("F4", f4_hover_jdk_type),
    ("F5", f5_hover_generic_local),
];

/// Run group `group`'s scenarios.
pub(super) fn run(group: char, session: &mut Session<'_>, plan: &Plan) {
    let scenarios = match group {
        'E' => GROUP_E,
        'F' => GROUP_F,
        _ => &[],
    };
    for (id, scenario) in scenarios {
        let Some(spec) = catalog::find(id) else {
            continue;
        };
        if let Some(capability) = spec.capability
            && !session.offers(capability)
        {
            session.record(spec, spec.title, 0, (Outcome::NotOffered, None));
            continue;
        }
        scenario(session, plan, spec);
    }
}

// ---------------------------------------------------------------------------
// Group E.

/// E1: completion just after the `.` of a member select, the member's name
/// still written after the cursor, so the prefix is empty. A list marked
/// incomplete that holds items also passes, because the client asks again
/// as the person types the name on, which E2 measures (REQ-3992).
fn e1_member(session: &mut Session<'_>, plan: &Plan, spec: &'static Spec) {
    each_site(
        session,
        plan,
        Category::MemberSelect,
        |session, site, round| {
            let Expected::Label(name) = &site.expected else {
                return;
            };
            let outcome =
                complete_judged(session, site, false, |a| check::completion_covers(a, name));
            session.record(spec, spec.title, round, outcome);
        },
    );
}

/// E2: delete a member select's name, then type it back one character at a
/// time at a person's pace, completing after each keystroke and re-querying
/// with `TriggerForIncompleteCompletions` when the last list was incomplete
/// (REQ-3958). Each figure runs from the keystroke's `didChange` to the
/// completion's first byte.
fn e2_typed_prefix(session: &mut Session<'_>, plan: &Plan, spec: &'static Spec) {
    each_site(
        session,
        plan,
        Category::MemberSelect,
        |session, site, round| {
            let Expected::Label(name) = &site.expected else {
                return;
            };
            let mut buffer = match Buffer::open(session, &site.file) {
                Ok(buffer) => buffer,
                Err(e) => {
                    session.record(spec, TYPED_FIGURES[0], round, (judge::failure(&e), None));
                    return;
                }
            };
            let at = site.position;
            let removed = buffer.edit(session, at, at.shifted(utf16_len(name)), "");
            if let Err(e) = removed {
                session.record(spec, TYPED_FIGURES[0], round, (judge::failure(&e), None));
                return;
            }
            // The list a person sees on reaching the empty prefix decides whether
            // the first keystroke re-queries.
            let context = buffer.completion_context(session, at, false);
            let mut incomplete = session
                .request(COMPLETION, completion_params(&buffer.uri, at, context))
                .is_ok_and(|r| is_incomplete(&r.result));
            let mut typed_at = Instant::now();
            let mut typed = 0;
            for (k, figure) in TYPED_FIGURES.iter().enumerate().take(name.chars().count()) {
                std::thread::sleep(
                    (typed_at + KEYSTROKE_PACE).saturating_duration_since(Instant::now()),
                );
                let (insert_at, key) = keystroke(at, name, k + 1);
                let sent = match buffer.edit(session, insert_at, insert_at, &key) {
                    Ok(sent) => sent,
                    Err(e) => {
                        session.record(spec, figure, round, (judge::failure(&e), None));
                        break;
                    }
                };
                typed_at = sent;
                typed = k + 1;
                let cursor = at.shifted(utf16_len(&prefix(name, typed)));
                let context = buffer.completion_context(session, cursor, incomplete);
                let response =
                    session.request(COMPLETION, completion_params(&buffer.uri, cursor, context));
                if let Ok(r) = &response {
                    incomplete = is_incomplete(&r.result);
                }
                let outcome = judge_from(response, sent, |a| check::completion_has(a, name));
                session.record(spec, figure, round, outcome);
            }
            let cursor = at.shifted(utf16_len(&prefix(name, typed)));
            let rest: String = name.chars().skip(typed).collect();
            let _ = buffer.edit(session, cursor, cursor, &rest);
        },
    );
}

/// E3: completion just after the `.` of `Type.`, expecting the static member.
fn e3_static_member(session: &mut Session<'_>, plan: &Plan, spec: &'static Spec) {
    complete_at_sites(session, plan, spec, Category::StaticSelect, false);
}

/// E4: completion at a statement start with an empty prefix, and with the
/// expected name's first three characters typed there as a statement of its
/// own.
fn e4_unqualified(session: &mut Session<'_>, plan: &Plan, spec: &'static Spec) {
    const EMPTY: &str = "completion of unqualified names, empty prefix";
    const TYPED: &str = "completion of unqualified names, three-character prefix";
    each_site(
        session,
        plan,
        Category::UnqualifiedName,
        |session, site, round| {
            let outcome = complete_once(session, site, false);
            session.record(spec, EMPTY, round, outcome);
            let Expected::Label(name) = &site.expected else {
                return;
            };
            let typed = prefix(name, 3);
            let outcome =
                with_line_inserted(session, site, &format!("{typed};"), |session, buffer| {
                    let cursor = site.position.shifted(utf16_len(&typed));
                    let context = buffer.completion_context(session, cursor, false);
                    let response = session
                        .request(COMPLETION, completion_params(&buffer.uri, cursor, context));
                    judge::judge(response, false, |a| check::completion_has(a, name))
                });
            session.record(spec, TYPED, round, outcome);
        },
    );
}

/// E5: completion at a use of a type after its import is removed, expecting
/// the type among the candidates (REQ-3959's condition).
fn e5_not_imported(session: &mut Session<'_>, plan: &Plan, spec: &'static Spec) {
    each_site(
        session,
        plan,
        Category::ImportedType,
        |session, site, round| {
            let Some(outcome) =
                with_import_removed(session, site, |session, buffer, name, cursor, _| {
                    let context = buffer.completion_context(session, cursor, false);
                    let response = session
                        .request(COMPLETION, completion_params(&buffer.uri, cursor, context));
                    judge::judge(response, false, |a| check::completion_has(a, name))
                })
            else {
                return;
            };
            session.record(spec, spec.title, round, outcome);
        },
    );
}

/// E6: completion at the class name after `new`.
fn e6_constructor(session: &mut Session<'_>, plan: &Plan, spec: &'static Spec) {
    complete_at_sites(session, plan, spec, Category::ConstructorCall, false);
}

/// E7: completion on a blank line of its own at a statement start, expecting
/// `if` and `return`. The line is inserted because a server completes at an
/// existing statement's first word as at a prefix, and offers no keyword
/// before `return null;` (RES-1050: "blank line in a method body").
fn e7_statement_start(session: &mut Session<'_>, plan: &Plan, spec: &'static Spec) {
    each_site(
        session,
        plan,
        Category::StatementStart,
        |session, site, round| {
            let outcome = with_line_inserted(session, site, "", |session, buffer| {
                let context = buffer.completion_context(session, site.position, false);
                let response = session.request(
                    COMPLETION,
                    completion_params(&buffer.uri, site.position, context),
                );
                judge::judge(response, false, |a| {
                    judge::satisfies(COMPLETION, &site.expected, a)
                })
            });
            session.record(spec, spec.title, round, outcome);
        },
    );
}

/// E8: completion at an annotation's name after `@`.
fn e8_annotation(session: &mut Session<'_>, plan: &Plan, spec: &'static Spec) {
    complete_at_sites(session, plan, spec, Category::AnnotationName, false);
}

/// E9: completion just after the `@` of a documentation block tag.
fn e9_javadoc_tag(session: &mut Session<'_>, plan: &Plan, spec: &'static Spec) {
    complete_at_sites(session, plan, spec, Category::JavadocTag, false);
}

/// E10: completion after `x.` where `x` is an implicitly typed lambda
/// parameter.
fn e10_lambda_parameter(session: &mut Session<'_>, plan: &Plan, spec: &'static Spec) {
    complete_at_sites(session, plan, spec, Category::LambdaParameterSelect, false);
}

/// E11: completion after a call returning a parameterized type.
fn e11_generic_chain(session: &mut Session<'_>, plan: &Plan, spec: &'static Spec) {
    complete_at_sites(session, plan, spec, Category::GenericChain, false);
}

/// E12: completion just after the `::` of a method reference.
fn e12_method_reference(session: &mut Session<'_>, plan: &Plan, spec: &'static Spec) {
    complete_at_sites(session, plan, spec, Category::MethodReference, false);
}

/// E13: completion before a class body's closing brace, expecting a method
/// the class can override.
fn e13_override(session: &mut Session<'_>, plan: &Plan, spec: &'static Spec) {
    complete_at_sites(session, plan, spec, Category::OverrideSite, false);
}

/// E14: completion inside a string literal, inside a line comment, and inside
/// a block comment, each expecting an empty list. A documentation comment is
/// no site: a server rightly completes a word there to the types and tags it
/// can link, so an empty list would fail the servers that know Javadoc.
fn e14_no_completion(session: &mut Session<'_>, plan: &Plan, spec: &'static Spec) {
    for (category, figure) in [
        (
            Category::StringLiteral,
            "completion in a string, expecting none",
        ),
        (
            Category::LineComment,
            "completion in a line comment, expecting none",
        ),
        (
            Category::BlockComment,
            "completion in a block comment, expecting none",
        ),
    ] {
        each_site(session, plan, category, |session, site, round| {
            let outcome = complete_once(session, site, false);
            session.record(spec, figure, round, outcome);
        });
    }
}

/// E15: `completionItem/resolve` on the expected item of an E1 list, asked
/// again as its name is typed until the list holds it, and on the expected
/// type of an E5 list, a top-level type, whose resolved item must carry the
/// edit that imports it from its package (REQ-3959, REQ-4008). Timed from
/// the resolve's first byte to its answer's.
fn e15_resolve(session: &mut Session<'_>, plan: &Plan, spec: &'static Spec) {
    const MEMBER: &str = "completionItem/resolve on a member";
    const IMPORT: &str = "completionItem/resolve with the import edit";
    let offered =
        session.provider_options("completionProvider")["resolveProvider"].as_bool() == Some(true);
    if !offered {
        session.record(spec, MEMBER, 0, (Outcome::NotOffered, None));
        session.record(spec, IMPORT, 0, (Outcome::NotOffered, None));
        return;
    }
    each_site(
        session,
        plan,
        Category::MemberSelect,
        |session, site, round| {
            let Expected::Label(name) = &site.expected else {
                return;
            };
            let outcome = resolve_member(session, site, name);
            session.record(spec, MEMBER, round, outcome);
        },
    );
    each_site(
        session,
        plan,
        Category::ImportedType,
        |session, site, round| {
            let Some(outcome) =
                with_import_removed(session, site, |session, buffer, name, cursor, package| {
                    let context = buffer.completion_context(session, cursor, false);
                    let list = session
                        .request(COMPLETION, completion_params(&buffer.uri, cursor, context));
                    resolve_item(session, list, name, package, |resolved, item| {
                        has_import_edit(resolved, package) || has_import_edit(item, package)
                    })
                })
            else {
                return;
            };
            session.record(spec, IMPORT, round, outcome);
        },
    );
}

/// E15's member case at `site`: the member `name` written there is cleared
/// and typed back one character at a time, asking after each until the list
/// holds `name`, whose item is then resolved and must come back with its
/// label; the rest of the name is typed back after. Timed from the
/// resolve's first byte to its answer's.
fn resolve_member(session: &mut Session<'_>, site: &Site, name: &str) -> (Outcome, Option<f64>) {
    let mut buffer = match Buffer::open(session, &site.file) {
        Ok(buffer) => buffer,
        Err(e) => return (judge::failure(&e), None),
    };
    let at = site.position;
    let end = at.shifted(utf16_len(name));
    let written = offset(&buffer.text, at)
        .zip(offset(&buffer.text, end))
        .is_some_and(|(from, to)| buffer.text[from..to] == *name);
    if !written {
        return (Outcome::Error, None);
    }
    if let Err(e) = buffer.edit(session, at, end, "") {
        return (judge::failure(&e), None);
    }
    let mut typed = 0;
    let mut failure = None;
    let found = listed_after_prefix(name, |k| {
        while typed < k {
            let (here, key) = keystroke(at, name, typed + 1);
            if let Err(e) = buffer.edit(session, here, here, &key) {
                failure = Some(judge::failure(&e));
                return None;
            }
            typed += 1;
        }
        let cursor = at.shifted(utf16_len(&prefix(name, k)));
        let context = buffer.completion_context(session, cursor, false);
        match session.request(COMPLETION, completion_params(&buffer.uri, cursor, context)) {
            Ok(response) => match response.result {
                Ok(answer) => Some(answer),
                Err(_) => {
                    failure = Some(Outcome::Error);
                    None
                }
            },
            Err(e) => {
                failure = Some(judge::failure(&e));
                None
            }
        }
    });
    let outcome = match found {
        Some((_, item)) => {
            let response = session.request(RESOLVE, item);
            judge::judge(response, false, |resolved| {
                resolved.get("label").and_then(Value::as_str).is_some()
            })
        }
        None => (failure.unwrap_or(Outcome::Failed), None),
    };
    let cursor = at.shifted(utf16_len(&prefix(name, typed)));
    let rest: String = name.chars().skip(typed).collect();
    let _ = buffer.edit(session, cursor, cursor, &rest);
    outcome
}

/// E16: the list at the statement starts whose scope holds the most names,
/// locals and fields together, timed to its last byte because a long list's
/// cost is in its transfer, with the list's size recorded beside it.
fn e16_largest_list(session: &mut Session<'_>, plan: &Plan, spec: &'static Spec) {
    let facts = session.facts;
    let sites = facts.largest_scopes(plan.positions);
    for round in 0..plan.rounds {
        for site in &sites {
            let mut count = None;
            let outcome = match Buffer::open(session, &site.file) {
                Ok(buffer) => {
                    let context = buffer.completion_context(session, site.position, false);
                    let response = session.request(
                        COMPLETION,
                        completion_params(&buffer.uri, site.position, context),
                    );
                    judge::judge(response, true, |a| {
                        count = Some(check::completion_count(a));
                        judge::satisfies(COMPLETION, &site.expected, a)
                    })
                }
                Err(e) => (judge::failure(&e), None),
            };
            session.record(spec, spec.title, round, outcome);
            if let (Outcome::Passed, Some(count)) = (outcome.0, count) {
                session.record_once_in(spec.id, "items in the list", Unit::Count, count as f64);
            }
        }
    }
}

/// E17: completion at a member select whose statement has lost its trailing
/// semicolon.
fn e17_broken_code(session: &mut Session<'_>, plan: &Plan, spec: &'static Spec) {
    each_site(
        session,
        plan,
        Category::MemberSelect,
        |session, site, round| {
            let outcome = (|| -> Result<Option<(Outcome, Option<f64>)>> {
                let mut buffer = Buffer::open(session, &site.file)?;
                let from = offset(&buffer.text, site.position)
                    .context("the site is past the file's end")?;
                let Some(semicolon) = statement_end(&buffer.text, from) else {
                    return Ok(None);
                };
                let at = pos_of(&buffer.text, semicolon);
                buffer.edit(session, at, at.shifted(1), "")?;
                let context = buffer.completion_context(session, site.position, false);
                let response = session.request(
                    COMPLETION,
                    completion_params(&buffer.uri, site.position, context),
                );
                let outcome = judge::judge(response, false, |a| {
                    judge::satisfies(COMPLETION, &site.expected, a)
                });
                buffer.edit(session, at, at, ";")?;
                Ok(Some(outcome))
            })();
            // A select whose statement has no `;` to take away is no site,
            // and still records one, so the figure's count says so
            // (REQ-4012).
            let outcome = match outcome {
                Ok(Some(outcome)) => outcome,
                Ok(None) => (Outcome::NoSite, None),
                Err(e) => (judge::failure(&e), None),
            };
            session.record(spec, spec.title, round, outcome);
        },
    );
}

// ---------------------------------------------------------------------------
// Group F.

/// F1: signature help just after the `(` of a call to an overloaded method,
/// expecting a signature naming it with parameter 0 active.
fn f1_signature_help(session: &mut Session<'_>, plan: &Plan, spec: &'static Spec) {
    signature_help_at_sites(session, plan, spec, Category::OverloadedCall);
}

/// F2: signature help at a call's second argument, expecting parameter 1
/// active.
fn f2_active_parameter(session: &mut Session<'_>, plan: &Plan, spec: &'static Spec) {
    signature_help_at_sites(session, plan, spec, Category::SecondArgument);
}

/// F3: hover on a call of a project method, expecting its return type.
fn f3_hover_project(session: &mut Session<'_>, plan: &Plan, spec: &'static Spec) {
    hover_at_sites(
        session,
        plan,
        spec,
        Category::CallSite,
        |answer, expected| judge::satisfies(HOVER, expected, answer),
    );
}

/// F4: hover on a use of a JDK type, expecting the type's name.
fn f4_hover_jdk_type(session: &mut Session<'_>, plan: &Plan, spec: &'static Spec) {
    hover_at_sites(
        session,
        plan,
        spec,
        Category::JdkType,
        |answer, expected| match expected {
            Expected::Target(target) => check::hover_contains(answer, &target.name),
            _ => false,
        },
    );
}

/// F5: hover on a use of a local of a parameterized type, expecting the type
/// with its type arguments.
fn f5_hover_generic_local(session: &mut Session<'_>, plan: &Plan, spec: &'static Spec) {
    hover_at_sites(
        session,
        plan,
        spec,
        Category::GenericLocal,
        |answer, expected| judge::satisfies(HOVER, expected, answer),
    );
}

// ---------------------------------------------------------------------------
// The steps the scenarios share.

/// Run `body` at each of `category`'s sites in every round.
fn each_site(
    session: &mut Session<'_>,
    plan: &Plan,
    category: Category,
    mut body: impl FnMut(&mut Session<'_>, &Site, usize),
) {
    let facts = session.facts;
    let sites = facts.positions(category, plan.positions);
    for round in 0..plan.rounds {
        for site in &sites {
            body(session, site, round);
        }
    }
}

/// Complete at every site of `category`, judging against the site's
/// expectation, under the scenario's title.
fn complete_at_sites(
    session: &mut Session<'_>,
    plan: &Plan,
    spec: &'static Spec,
    category: Category,
    to_last_byte: bool,
) {
    each_site(session, plan, category, |session, site, round| {
        let outcome = complete_once(session, site, to_last_byte);
        session.record(spec, spec.title, round, outcome);
    });
}

/// One completion at `site`, judged against its expectation.
fn complete_once(
    session: &mut Session<'_>,
    site: &Site,
    to_last_byte: bool,
) -> (Outcome, Option<f64>) {
    complete_judged(session, site, to_last_byte, |a| {
        judge::satisfies(COMPLETION, &site.expected, a)
    })
}

/// One completion at `site`, passing when `passes` accepts the answer.
fn complete_judged(
    session: &mut Session<'_>,
    site: &Site,
    to_last_byte: bool,
    passes: impl FnOnce(&Value) -> bool,
) -> (Outcome, Option<f64>) {
    let buffer = match Buffer::open(session, &site.file) {
        Ok(buffer) => buffer,
        Err(e) => return (judge::failure(&e), None),
    };
    let context = buffer.completion_context(session, site.position, false);
    let response = session.request(
        COMPLETION,
        completion_params(&buffer.uri, site.position, context),
    );
    judge::judge(response, to_last_byte, passes)
}

/// Signature help at every site of `category`, with the trigger character
/// before the site when the server lists it.
fn signature_help_at_sites(
    session: &mut Session<'_>,
    plan: &Plan,
    spec: &'static Spec,
    category: Category,
) {
    each_site(session, plan, category, |session, site, round| {
        let outcome = match Buffer::open(session, &site.file) {
            Ok(buffer) => {
                let triggers =
                    trigger_characters(&session.provider_options("signatureHelpProvider"));
                let mut context =
                    trigger_context(buffer.char_before(site.position), &triggers, false);
                context["isRetrigger"] = json!(false);
                let params = json!({
                    "textDocument": {"uri": buffer.uri},
                    "position": position(site.position),
                    "context": context,
                });
                let response = session.request(SIGNATURE_HELP, params);
                judge::judge(response, false, |a| {
                    judge::satisfies(SIGNATURE_HELP, &site.expected, a)
                })
            }
            Err(e) => (judge::failure(&e), None),
        };
        session.record(spec, spec.title, round, outcome);
    });
}

/// Hover at every site of `category`, judged by `check`.
fn hover_at_sites(
    session: &mut Session<'_>,
    plan: &Plan,
    spec: &'static Spec,
    category: Category,
    check: impl Fn(&Value, &Expected) -> bool,
) {
    each_site(session, plan, category, |session, site, round| {
        let outcome = match session.open(&site.file) {
            Ok(uri) => {
                let params =
                    json!({"textDocument": {"uri": uri}, "position": position(site.position)});
                let response = session.request(HOVER, params);
                judge::judge(response, false, |a| check(a, &site.expected))
            }
            Err(e) => (judge::failure(&e), None),
        };
        session.record(spec, spec.title, round, outcome);
    });
}

/// Insert `line` as a line of its own at a statement start `site`, indented
/// as the statement, run `body`, and remove the line again.
fn with_line_inserted(
    session: &mut Session<'_>,
    site: &Site,
    line: &str,
    body: impl FnOnce(&mut Session<'_>, &Buffer) -> (Outcome, Option<f64>),
) -> (Outcome, Option<f64>) {
    let mut buffer = match Buffer::open(session, &site.file) {
        Ok(buffer) => buffer,
        Err(e) => return (judge::failure(&e), None),
    };
    let at = site.position;
    let indent = buffer.indent_before(at);
    let inserted = format!("{line}\n{indent}");
    if let Err(e) = buffer.edit(session, at, at, &inserted) {
        return (judge::failure(&e), None);
    }
    let outcome = body(session, &buffer);
    let end = Pos(at.line() + 1, utf16_len(&indent));
    let _ = buffer.edit(session, at, end, "");
    outcome
}

/// Remove the import at `site`, run `body` at the end of the type's first
/// use with the type's simple name, the cursor and the type's package, and
/// put the import back. `None` when the site's line isn't a lone import.
fn with_import_removed(
    session: &mut Session<'_>,
    site: &Site,
    body: impl FnOnce(&mut Session<'_>, &Buffer, &str, Pos, &str) -> (Outcome, Option<f64>),
) -> Option<(Outcome, Option<f64>)> {
    let Expected::Target(target) = &site.expected else {
        return None;
    };
    let line = site.position.line();
    let used = target.occurrences.iter().find(|o| o.range.0 > line)?;
    let package = target
        .class_name
        .as_deref()
        .and_then(|c| c.rsplit_once('.'))
        .map_or("", |(package, _)| package);
    let mut buffer = match Buffer::open(session, &site.file) {
        Ok(buffer) => buffer,
        Err(e) => return Some((judge::failure(&e), None)),
    };
    let import = buffer.line(line)?;
    if !(import.trim_start().starts_with("import ") && import.trim_end().ends_with(';')) {
        return None;
    }
    let import = format!("{import}\n");
    if let Err(e) = buffer.edit(session, Pos(line, 0), Pos(line + 1, 0), "") {
        return Some((judge::failure(&e), None));
    }
    let cursor = Pos(used.range.2 - 1, used.range.3);
    let outcome = body(session, &buffer, &target.name, cursor, package);
    let _ = buffer.edit(session, Pos(line, 0), Pos(line, 0), &import);
    Some(outcome)
}

/// Resolve the item labeled `label` in the completion `list`, preferring one
/// that names `package`, and judge the resolved item with `check`, which
/// also sees the item as the list gave it. Timed to the resolve's answer.
fn resolve_item(
    session: &mut Session<'_>,
    list: Result<crate::lsp_client::Response>,
    label: &str,
    package: &str,
    check: impl FnOnce(&Value, &Value) -> bool,
) -> (Outcome, Option<f64>) {
    let list = match list {
        Ok(list) => list,
        Err(e) => return (judge::failure(&e), None),
    };
    let Ok(answer) = &list.result else {
        return (Outcome::Error, None);
    };
    let Some(item) = find_item(answer, label, package) else {
        return (Outcome::Failed, None);
    };
    let response = session.request(RESOLVE, item.clone());
    judge::judge(response, false, |resolved| {
        resolved.is_object() && check(resolved, &item)
    })
}

/// The outcome of `response` under `check`, timed from `start` to the
/// response's first byte.
fn judge_from(
    response: Result<crate::lsp_client::Response>,
    start: Instant,
    check: impl FnOnce(&Value) -> bool,
) -> (Outcome, Option<f64>) {
    let first = response.as_ref().ok().map(|r| r.first);
    let (outcome, took) = judge::judge(response, false, check);
    (outcome, took.and(first.map(|first| seconds(first, start))))
}

/// An open document as the scenario last sent it, so an edit can be sent as
/// a range or, to a server that syncs whole documents, as the full text.
struct Buffer {
    uri: String,
    text: String,
    full: bool,
}

impl Buffer {
    /// Open `file` and read the text the server was given.
    fn open(session: &mut Session<'_>, file: &Path) -> Result<Buffer> {
        let uri = session.open(file)?;
        let text =
            std::fs::read_to_string(file).with_context(|| format!("reading {}", file.display()))?;
        Ok(Buffer {
            uri,
            text,
            full: sync_kind(&session.capabilities) == 1,
        })
    }

    /// Replace `start..end` with `new` and send the change.
    fn edit(
        &mut self,
        session: &mut Session<'_>,
        start: Pos,
        end: Pos,
        new: &str,
    ) -> Result<Instant> {
        self.text = replace(&self.text, start, end, new).context("an edit outside the document")?;
        let change = if self.full {
            json!([{"text": self.text}])
        } else {
            json!([{"range": {"start": position(start), "end": position(end)}, "text": new}])
        };
        session.client.change(&self.uri, change)
    }

    /// The character just before `at`.
    fn char_before(&self, at: Pos) -> Option<char> {
        let end = offset(&self.text, at)?;
        self.text[..end].chars().next_back()
    }

    /// Line `line`'s text, without its line break.
    fn line(&self, line: u32) -> Option<String> {
        let start = offset(&self.text, Pos(line, 0))?;
        let rest = &self.text[start..];
        Some(rest[..rest.find('\n').unwrap_or(rest.len())].to_string())
    }

    /// The whitespace before `at` on its line, or nothing when other text
    /// precedes it.
    fn indent_before(&self, at: Pos) -> String {
        let (Some(start), Some(end)) = (
            offset(&self.text, Pos(at.line(), 0)),
            offset(&self.text, at),
        ) else {
            return String::new();
        };
        let before = &self.text[start..end];
        if before.chars().all(char::is_whitespace) {
            before.to_string()
        } else {
            String::new()
        }
    }

    /// The completion context at `at`: a re-query after an incomplete list,
    /// the trigger character before `at` when the server lists it, or an
    /// invocation.
    fn completion_context(&self, session: &mut Session<'_>, at: Pos, incomplete: bool) -> Value {
        let triggers = trigger_characters(&session.provider_options("completionProvider"));
        trigger_context(self.char_before(at), &triggers, incomplete)
    }
}

/// The `textDocument/completion` parameters at `at`.
fn completion_params(uri: &str, at: Pos, context: Value) -> Value {
    let mut params = json!({"textDocument": {"uri": uri}, "position": position(at)});
    params["context"] = context;
    params
}

/// An LSP `Position`.
fn position(at: Pos) -> Value {
    json!({"line": at.line(), "character": at.character()})
}

/// A context with `triggerKind` 3 after an incomplete list, 2 with the
/// character before the cursor when it is one of `triggers`, and 1 otherwise.
fn trigger_context(before: Option<char>, triggers: &[String], incomplete: bool) -> Value {
    if incomplete {
        return json!({"triggerKind": 3});
    }
    match before.map(String::from) {
        Some(c) if triggers.contains(&c) => json!({"triggerKind": 2, "triggerCharacter": c}),
        _ => json!({"triggerKind": 1}),
    }
}

/// The `triggerCharacters` of a provider's options.
fn trigger_characters(provider: &Value) -> Vec<String> {
    provider["triggerCharacters"]
        .as_array()
        .map(|t| {
            t.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// The `TextDocumentSyncKind` a server advertises for changes.
fn sync_kind(capabilities: &Value) -> u64 {
    let sync = &capabilities["textDocumentSync"];
    sync.as_u64()
        .or_else(|| sync["change"].as_u64())
        .unwrap_or(0)
}

/// Whether a completion answer is a list marked incomplete.
fn is_incomplete(result: &std::result::Result<Value, Value>) -> bool {
    result
        .as_ref()
        .is_ok_and(|a| a["isIncomplete"].as_bool() == Some(true))
}

/// The item labeled `label` in a completion answer, preferring one whose
/// detail or label details name `package`.
fn find_item(answer: &Value, label: &str, package: &str) -> Option<Value> {
    let items = match answer {
        Value::Array(items) => items.as_slice(),
        _ => answer["items"].as_array().map_or(&[][..], Vec::as_slice),
    };
    let matching: Vec<&Value> = items
        .iter()
        .filter(|item| check::completion_has(&json!([item]), label))
        .collect();
    let names_package = |item: &Value| {
        !package.is_empty()
            && [&item["detail"], &item["labelDetails"]["description"]]
                .iter()
                .filter_map(|v| v.as_str())
                .any(|text| text.contains(package))
    };
    matching
        .iter()
        .find(|item| names_package(item))
        .or(matching.first())
        .map(|item| (*item).clone())
}

/// The item labeled `label` in the first list that holds it, with the
/// characters of `label` typed when it was asked: `list(k)` answers with
/// the first `k` typed, from none to the whole label, so a server that cuts
/// a long list by its ranking still lists the label once its prefix narrows
/// the list (REQ-4008).
fn listed_after_prefix(
    label: &str,
    mut list: impl FnMut(usize) -> Option<Value>,
) -> Option<(usize, Value)> {
    for k in 0..=label.chars().count() {
        let answer = list(k)?;
        if let Some(item) = find_item(&answer, label, "") {
            return Some((k, item));
        }
    }
    None
}

/// Whether an item's `additionalTextEdits` add an import naming `package`.
fn has_import_edit(item: &Value, package: &str) -> bool {
    item["additionalTextEdits"].as_array().is_some_and(|edits| {
        edits
            .iter()
            .filter_map(|e| e["newText"].as_str())
            .any(|text| text.contains("import") && text.contains(package))
    })
}

/// The first `n` characters of `name`.
fn prefix(name: &str, n: usize) -> String {
    name.chars().take(n).collect()
}

/// The length of `text` in UTF-16 code units.
fn utf16_len(text: &str) -> u32 {
    text.chars().map(|c| c.len_utf16() as u32).sum()
}

/// The `k`th keystroke of typing `name` at `at`, counting from 1: where it
/// inserts, after the `k - 1` characters already typed, and what.
fn keystroke(at: Pos, name: &str, k: usize) -> (Pos, String) {
    let typed = prefix(name, k - 1);
    let key: String = name.chars().skip(k - 1).take(1).collect();
    (at.shifted(utf16_len(&typed)), key)
}

/// The byte offset of the UTF-16 position `at` in `text`, or `None` when it
/// is past the line's end or splits a character.
fn offset(text: &str, at: Pos) -> Option<usize> {
    let mut start = 0;
    for _ in 0..at.line() {
        start += text[start..].find('\n')? + 1;
    }
    let rest = &text[start..];
    let line = &rest[..rest.find('\n').unwrap_or(rest.len())];
    let mut units = 0;
    for (i, c) in line.char_indices() {
        if units == at.character() {
            return Some(start + i);
        }
        units += c.len_utf16() as u32;
    }
    (units == at.character()).then_some(start + line.len())
}

/// The UTF-16 position of the byte offset `at` in `text`.
fn pos_of(text: &str, at: usize) -> Pos {
    let before = &text[..at];
    let line_start = before.rfind('\n').map_or(0, |i| i + 1);
    let line = before.matches('\n').count() as u32;
    Pos(line, utf16_len(&before[line_start..]))
}

/// The byte offset of the `;` that ends the statement holding byte `from`:
/// the first one outside strings and comments at the statement's level,
/// once every parenthesis or bracket open at `from` has closed, so a select
/// among a call's arguments ends with the call's statement. `None` when a
/// `}` closes the statement's block first, or when a `{` opens at its level
/// after a parenthesis open at `from` closed, as after a `for` header.
fn statement_end(text: &str, from: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut open: Vec<u8> = Vec::new();
    // The nesting of the statement's level, and whether `from` is inside
    // parentheses or brackets on it.
    let mut level: Option<(usize, bool)> = None;
    let mut i = 0;
    while i < bytes.len() {
        if level.is_none() && i >= from {
            let inner = open.iter().rev().take_while(|b| **b != b'{').count();
            level = Some((open.len() - inner, inner > 0));
        }
        match bytes[i] {
            quote @ (b'"' | b'\'') => {
                i += 1;
                while i < bytes.len() && bytes[i] != quote && bytes[i] != b'\n' {
                    i += if bytes[i] == b'\\' { 2 } else { 1 };
                }
            }
            b'/' if bytes.get(i + 1) == Some(&b'/') => {
                i += text[i..].find('\n')?;
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                i += text[i + 2..].find("*/")? + 3;
            }
            bracket @ (b'(' | b'[' | b'{') => {
                if bracket == b'{'
                    && let Some((depth, true)) = level
                    && open.len() == depth
                {
                    return None;
                }
                open.push(bracket);
            }
            b')' | b']' | b'}' => {
                open.pop();
                if level.is_some_and(|(depth, _)| open.len() < depth) {
                    return None;
                }
            }
            b';' if level.is_some_and(|(depth, _)| open.len() == depth) => return Some(i),
            _ => {}
        }
        i += 1;
    }
    None
}

/// Replace `start..end` of `text` with `new`, or `None` when the range is
/// outside the text or reversed.
fn replace(text: &str, start: Pos, end: Pos, new: &str) -> Option<String> {
    let (from, to) = (offset(text, start)?, offset(text, end)?);
    if from > to {
        return None;
    }
    Some(format!("{}{new}{}", &text[..from], &text[to..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_keystroke_inserts_after_the_typed_characters_in_utf16_units() {
        let at = Pos(3, 10);
        assert_eq!(keystroke(at, "size", 1), (Pos(3, 10), "s".to_string()));
        assert_eq!(keystroke(at, "size", 3), (Pos(3, 12), "z".to_string()));
        // A character outside the basic plane takes two UTF-16 units.
        assert_eq!(keystroke(at, "𝒳ab", 2), (Pos(3, 12), "a".to_string()));
        assert_eq!(keystroke(at, "éab", 3), (Pos(3, 12), "b".to_string()));
    }

    #[test]
    fn typing_a_name_back_after_deleting_it_restores_the_text() {
        let text = "class A {\n  void f() { list.size(); }\n}\n";
        let at = Pos(1, 18);
        let mut edited = replace(text, at, at.shifted(utf16_len("size")), "").unwrap();
        assert_eq!(edited, "class A {\n  void f() { list.(); }\n}\n");
        for k in 1..=3 {
            let (insert_at, key) = keystroke(at, "size", k);
            edited = replace(&edited, insert_at, insert_at, &key).unwrap();
        }
        assert_eq!(edited, "class A {\n  void f() { list.siz(); }\n}\n");
        let cursor = at.shifted(3);
        assert_eq!(replace(&edited, cursor, cursor, "e").unwrap(), text);
    }

    #[test]
    fn an_offset_counts_utf16_units_and_rejects_a_position_past_the_line() {
        let text = "ab\n𝒳c\n";
        assert_eq!(offset(text, Pos(0, 2)), Some(2));
        assert_eq!(offset(text, Pos(1, 2)), Some(7));
        assert_eq!(offset(text, Pos(1, 3)), Some(8));
        assert_eq!(offset(text, Pos(0, 3)), None);
        assert_eq!(pos_of(text, 7), Pos(1, 2));
    }

    #[test]
    fn the_context_requeries_an_incomplete_list_and_names_a_listed_trigger() {
        let triggers = vec![".".to_string(), "@".to_string()];
        assert_eq!(
            trigger_context(Some('.'), &triggers, false),
            json!({"triggerKind": 2, "triggerCharacter": "."})
        );
        assert_eq!(
            trigger_context(Some(':'), &triggers, false),
            json!({"triggerKind": 1})
        );
        assert_eq!(
            trigger_context(Some('.'), &triggers, true),
            json!({"triggerKind": 3})
        );
        assert_eq!(trigger_context(None, &[], false), json!({"triggerKind": 1}));
    }

    #[test]
    fn a_statement_ends_at_its_first_semicolon_outside_brackets_and_strings() {
        let text = "a.b(x -> { y(); }, \";\") // ;\n  .c();\nd;";
        let end = statement_end(text, 0).unwrap();
        assert_eq!(&text[end - 3..=end], "c();");
        assert_eq!(statement_end("{ f(a.b) }", 6), None);
    }

    /// REQ-4012: a select inside a call's parentheses ends where the call's
    /// statement does, and one in a `for` header has no statement end.
    #[test]
    fn a_select_inside_parentheses_ends_with_its_statement() {
        let text = "{\n  g(f(a.b), c);\n}";
        let end = statement_end(text, text.find("b)").unwrap()).unwrap();
        assert_eq!(&text[end - 1..=end], ");");
        assert_eq!(end, text.find(");").unwrap() + 1);
        let header = "{\n  for (int i = 0; i < a.n; i++) {\n    x();\n  }\n}";
        assert_eq!(statement_end(header, header.find("n;").unwrap()), None);
    }

    /// REQ-4008: a resolve check asks again as the label's prefix is typed
    /// until the list holds the label, so a list cut by ranking measures no
    /// resolve failure.
    #[test]
    fn resolve_asks_after_a_prefix_that_keeps_the_label_listed() {
        let members = ["equals", "getA", "getB", "getC", "getZ", "hashCode"];
        let mut asked = Vec::new();
        let found = listed_after_prefix("getZ", |k| {
            asked.push(k);
            let typed = prefix("getZ", k);
            let items: Vec<Value> = members
                .iter()
                .filter(|m| m.starts_with(&typed))
                .take(3)
                .map(|m| json!({"label": m}))
                .collect();
            Some(json!({"isIncomplete": true, "items": items}))
        });
        assert_eq!(found, Some((4, json!({"label": "getZ"}))));
        assert_eq!(asked, [0, 1, 2, 3, 4]);
        let found = listed_after_prefix("equals", |_| Some(json!([{"label": "equals"}])));
        assert_eq!(found.map(|(k, _)| k), Some(0));
        assert_eq!(listed_after_prefix("gone", |_| Some(json!([]))), None);
    }

    #[test]
    fn a_sync_kind_reads_from_a_number_or_options() {
        assert_eq!(sync_kind(&json!({"textDocumentSync": 1})), 1);
        assert_eq!(sync_kind(&json!({"textDocumentSync": {"change": 2}})), 2);
        assert_eq!(sync_kind(&json!({})), 0);
    }

    #[test]
    fn an_item_naming_the_package_wins_and_its_import_edit_is_found() {
        let answer = json!({"isIncomplete": true, "items": [
            {"label": "List", "detail": "java.awt"},
            {"label": "List", "detail": "java.util",
             "additionalTextEdits": [{"newText": "import java.util.List;\n"}]},
        ]});
        let item = find_item(&answer, "List", "java.util").unwrap();
        assert!(has_import_edit(&item, "java.util"));
        assert!(!has_import_edit(&answer["items"][0], "java.util"));
        assert!(is_incomplete(&Ok(answer)));
    }
}
