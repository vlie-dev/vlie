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
use super::super::session::Session;
use vlie_bench_harness::facts::check::{
    self, find_item, hover_names_target, is_incomplete, listed_after_prefix, resolves_with_import,
};
use vlie_bench_harness::facts::import_removal;
use vlie_bench_harness::facts::positions::{Category, Expected, Site};
use vlie_bench_harness::facts::schema::Pos;
use vlie_bench_harness::java_source::{is_lone_import, statement_end};
use vlie_bench_harness::judge;
use vlie_bench_harness::lsp_client::text::{
    char_before, is_written, keystroke, line_insertion, line_text, offset, pos_of, prefix, replace,
    utf16_len,
};
use vlie_bench_harness::lsp_client::{sync_kind, trigger_context};
use vlie_bench_harness::outcome::Outcome;
use vlie_bench_harness::record::Unit;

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
            let outcome = complete_judged(session, site, |a| check::completion_covers(a, name));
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
                    session.record(spec, TYPED_FIGURES[0], round, judge::failed(&e));
                    return;
                }
            };
            let at = site.position;
            let removed = buffer.edit(session, at, at.shifted(utf16_len(name)), "");
            if let Err(e) = removed {
                session.record(spec, TYPED_FIGURES[0], round, judge::failed(&e));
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
                        session.record(spec, figure, round, judge::failed(&e));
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
                let outcome = judge::judge_from(response, sent, |a| check::completion_has(a, name));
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
    complete_at_sites(session, plan, spec, Category::StaticSelect);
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
            let outcome = complete_once(session, site);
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
    complete_at_sites(session, plan, spec, Category::ConstructorCall);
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
    complete_at_sites(session, plan, spec, Category::AnnotationName);
}

/// E9: completion just after the `@` of a documentation block tag.
fn e9_javadoc_tag(session: &mut Session<'_>, plan: &Plan, spec: &'static Spec) {
    complete_at_sites(session, plan, spec, Category::JavadocTag);
}

/// E10: completion after `x.` where `x` is an implicitly typed lambda
/// parameter.
fn e10_lambda_parameter(session: &mut Session<'_>, plan: &Plan, spec: &'static Spec) {
    complete_at_sites(session, plan, spec, Category::LambdaParameterSelect);
}

/// E11: completion after a call returning a parameterized type.
fn e11_generic_chain(session: &mut Session<'_>, plan: &Plan, spec: &'static Spec) {
    complete_at_sites(session, plan, spec, Category::GenericChain);
}

/// E12: completion just after the `::` of a method reference.
fn e12_method_reference(session: &mut Session<'_>, plan: &Plan, spec: &'static Spec) {
    complete_at_sites(session, plan, spec, Category::MethodReference);
}

/// E13: completion before a class body's closing brace, expecting a method
/// the class can override.
fn e13_override(session: &mut Session<'_>, plan: &Plan, spec: &'static Spec) {
    complete_at_sites(session, plan, spec, Category::OverrideSite);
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
            let outcome = complete_once(session, site);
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
                        resolves_with_import(resolved, item, package)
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
        Err(e) => return judge::failed(&e),
    };
    let at = site.position;
    let end = at.shifted(utf16_len(name));
    if !is_written(&buffer.text, at, name) {
        return (Outcome::Error, None);
    }
    if let Err(e) = buffer.edit(session, at, end, "") {
        return judge::failed(&e);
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
            judge::judge(response, false, check::completion_label)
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
                Err(e) => judge::failed(&e),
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
                Err(e) => judge::failed(&e),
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
    hover_at_sites(session, plan, spec, Category::JdkType, hover_names_target);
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
) {
    each_site(session, plan, category, |session, site, round| {
        let outcome = complete_once(session, site);
        session.record(spec, spec.title, round, outcome);
    });
}

/// One completion at `site`, judged against its expectation.
fn complete_once(session: &mut Session<'_>, site: &Site) -> (Outcome, Option<f64>) {
    complete_judged(session, site, |a| {
        judge::satisfies(COMPLETION, &site.expected, a)
    })
}

/// One completion at `site`, passing when `passes` accepts the answer.
fn complete_judged(
    session: &mut Session<'_>,
    site: &Site,
    passes: impl FnOnce(&Value) -> bool,
) -> (Outcome, Option<f64>) {
    let buffer = match Buffer::open(session, &site.file) {
        Ok(buffer) => buffer,
        Err(e) => return judge::failed(&e),
    };
    let context = buffer.completion_context(session, site.position, false);
    let response = session.request(
        COMPLETION,
        completion_params(&buffer.uri, site.position, context),
    );
    judge::judge(response, false, passes)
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
                    trigger_context(char_before(&buffer.text, site.position), &triggers, false);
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
            Err(e) => judge::failed(&e),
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
            Err(e) => judge::failed(&e),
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
        Err(e) => return judge::failed(&e),
    };
    let at = site.position;
    let Some((inserted, end)) = line_insertion(&buffer.text, at, line) else {
        return (Outcome::NoSite, None);
    };
    if let Err(e) = buffer.edit(session, at, at, &inserted) {
        return judge::failed(&e);
    }
    let outcome = body(session, &buffer);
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
    let line = site.position.line();
    let removal = import_removal(&site.expected, &site.file, line)?;
    let mut buffer = match Buffer::open(session, &site.file) {
        Ok(buffer) => buffer,
        Err(e) => return Some(judge::failed(&e)),
    };
    let import = line_text(&buffer.text, line)?.to_string();
    if !is_lone_import(&import) {
        return None;
    }
    let start = offset(&buffer.text, Pos(line, 0))?;
    let end = offset(&buffer.text, Pos(line + 1, 0))?;
    let import = buffer.text[start..end].to_owned();
    if let Err(e) = buffer.edit(session, Pos(line, 0), Pos(line + 1, 0), "") {
        return Some(judge::failed(&e));
    }
    let outcome = body(
        session,
        &buffer,
        removal.name,
        removal.cursor,
        removal.package,
    );
    let _ = buffer.edit(session, Pos(line, 0), Pos(line, 0), &import);
    Some(outcome)
}

/// Resolve the item labeled `label` in the completion `list`, preferring one
/// that names `package`, and judge the resolved item with `check`, which
/// also sees the item as the list gave it. Timed to the resolve's answer.
fn resolve_item(
    session: &mut Session<'_>,
    list: Result<vlie_bench_harness::lsp_client::Response>,
    label: &str,
    package: &str,
    check: impl FnOnce(&Value, &Value) -> bool,
) -> (Outcome, Option<f64>) {
    let list = match list {
        Ok(list) => list,
        Err(e) => return judge::failed(&e),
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
        let change = content_change(self.full, &self.text, (start, end), new);
        session.client.change(&self.uri, change)
    }

    /// The completion context at `at`: a re-query after an incomplete list,
    /// the trigger character before `at` when the server lists it, or an
    /// invocation.
    fn completion_context(&self, session: &mut Session<'_>, at: Pos, incomplete: bool) -> Value {
        let triggers = trigger_characters(&session.provider_options("completionProvider"));
        trigger_context(char_before(&self.text, at), &triggers, incomplete)
    }
}

/// The `contentChanges` of an edit: the whole new `text` for a server that
/// syncs whole documents, else `new` at `range`.
pub(super) fn content_change(full: bool, text: &str, (start, end): (Pos, Pos), new: &str) -> Value {
    if full {
        json!([{"text": text}])
    } else {
        json!([{"range": {"start": position(start), "end": position(end)}, "text": new}])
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
