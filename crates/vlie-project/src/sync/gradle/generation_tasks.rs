// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Classification of failed Gradle tasks during `vlieGenerate` into user-source
//! compile errors versus annotation processor or source generator failures.

use rustc_hash::{FxHashMap, FxHashSet};

use super::{GenerationOutcome, attribute_task_failure, record_vlie_generate_failure};

#[derive(Default)]
pub(super) struct FailedTaskSummary {
    pub(super) generator_failures: usize,
    pub(super) ignored_compile_failures: usize,
}

/// Returns `true` when `task` is a Java or Kotlin compile task (analyzed from
/// source by Vlie) rather than a source generator or non-analyzed compiler
/// (`ksp*`, `kapt*`, `generate*`, `compileGroovy`, `compileScala`).
pub(super) fn is_compile_task(task: &str) -> bool {
    is_java_compile_task(task) || is_kotlin_compile_task(task)
}

fn is_java_compile_task(task: &str) -> bool {
    let name = task.rsplit(':').next().unwrap_or(task);
    name.strip_prefix("compile").is_some_and(|rest| {
        rest.chars().next().is_some_and(char::is_uppercase)
            && (rest.ends_with("Java") || rest.ends_with("JavaWithJavac"))
    })
}

fn is_kotlin_compile_task(task: &str) -> bool {
    let name = task.rsplit(':').next().unwrap_or(task);
    name.strip_prefix("compile").is_some_and(|rest| {
        rest.chars().next().is_some_and(char::is_uppercase) && rest.contains("Kotlin")
    })
}

fn is_gradle_section_boundary(trimmed: &str) -> bool {
    trimmed.starts_with("Execution failed for task '")
        || trimmed.starts_with("* What went wrong:")
        || trimmed.starts_with("* Try:")
        || trimmed.starts_with("* Get more help")
        || trimmed.starts_with("* Exception is:")
        || trimmed.starts_with("BUILD FAILED")
        || trimmed.starts_with("Deprecated Gradle features")
        || (trimmed.len() >= 5 && trimmed.bytes().all(|b| b == b'='))
}

/// Collects the lines belonging to each `Execution failed for task '<task>'.`
/// block in Gradle's failure report.
fn parse_task_failure_blocks(stderr: &str) -> FxHashMap<String, Vec<String>> {
    let mut blocks: FxHashMap<String, Vec<String>> = FxHashMap::default();
    let mut current_task: Option<String> = None;
    for line in stderr.lines() {
        let trimmed = line.trim();
        if let Some(task) = trimmed
            .strip_prefix("Execution failed for task '")
            .and_then(|rest| rest.split_once('\''))
            .map(|(task, _)| task)
        {
            current_task = Some(task.to_owned());
            blocks.entry(task.to_owned()).or_default();
            continue;
        }
        if is_gradle_section_boundary(trimmed) {
            current_task = None;
            continue;
        }
        if let Some(task) = &current_task
            && let Some(lines) = blocks.get_mut(task)
        {
            lines.push(line.to_owned());
        }
    }
    blocks
}

/// Extracts lines emitted between `> Task <task>` and the next task or failure
/// header, used as a per-task fallback when Gradle does not embed compiler
/// lines inside `Execution failed for task`.
fn task_output_section<'a>(text: &'a str, task: &str) -> Vec<&'a str> {
    let mut lines = Vec::new();
    let mut active = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("> Task ") {
            let header_task = rest.split_whitespace().next().unwrap_or("");
            active = header_task == task;
            continue;
        }
        if active {
            if trimmed.starts_with("FAILURE:") || is_gradle_section_boundary(trimmed) {
                break;
            }
            lines.push(line);
        }
    }
    lines
}

fn line_indicates_annotation_processor_failure(line: &str, is_java_with_owner: bool) -> bool {
    let trimmed = line.trim();
    if trimmed.contains("compiler.err.proc.") {
        return true;
    }
    if trimmed == "error: warnings found and -Werror specified" {
        return false;
    }
    trimmed.contains("An annotation processor threw an uncaught exception")
        || trimmed.contains("javax.annotation.processing.Processor")
        || trimmed.contains("Bad service configuration file")
        || trimmed.contains("Annotation processor '")
        || trimmed.contains("Could not instantiate an instance of processor")
        || trimmed.contains("Annotation processing failed")
        || (is_java_with_owner && trimmed.starts_with("error: "))
}

fn is_user_source_compile_failure(
    task: &str,
    block_lines: Option<&[String]>,
    stdout: &str,
    full_stderr: &str,
    has_registered_owner: bool,
    failed_java_compile_count: usize,
) -> bool {
    if !is_compile_task(task) {
        return false;
    }
    let Some(lines) = block_lines else {
        return false;
    };
    let is_compilation_cause = lines.iter().any(|line| {
        let cause = line.trim().trim_start_matches(['>', ' ']);
        cause.starts_with("Compilation failed")
            || cause.starts_with("Compilation error")
            || cause.starts_with("Kotlin compilation failed")
    });
    if !is_compilation_cause {
        return false;
    }
    if is_kotlin_compile_task(task) {
        return true;
    }
    let is_java_with_owner = has_registered_owner && is_java_compile_task(task);
    let detail_lines: Vec<&str> = lines
        .iter()
        .map(String::as_str)
        .map(str::trim)
        .filter(|l| {
            !l.is_empty()
                && !l.starts_with("> Compilation failed")
                && !l.starts_with("> Compilation error")
                && !l.starts_with("> Kotlin compilation failed")
                && !l.starts_with("> A failure occurred while executing")
        })
        .collect();
    let has_ap_failure = if !detail_lines.is_empty() {
        detail_lines
            .iter()
            .any(|line| line_indicates_annotation_processor_failure(line, is_java_with_owner))
    } else {
        let mut scoped = task_output_section(stdout, task);
        scoped.extend(task_output_section(full_stderr, task));
        if !scoped.is_empty() {
            scoped
                .iter()
                .any(|line| line_indicates_annotation_processor_failure(line, is_java_with_owner))
        } else if failed_java_compile_count == 1 {
            full_stderr
                .lines()
                .take_while(|line| {
                    let t = line.trim();
                    !t.starts_with("FAILURE:") && !t.starts_with("* What went wrong:")
                })
                .any(|line| line_indicates_annotation_processor_failure(line, is_java_with_owner))
        } else {
            false
        }
    };
    !has_ap_failure
}

pub(super) fn collect_failed_generator_tasks(
    output: &std::process::Output,
    task_owners: &FxHashMap<String, Vec<(String, String)>>,
    generator_deps: &FxHashMap<String, Vec<String>>,
    outcome: &mut GenerationOutcome,
) -> FailedTaskSummary {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let failure_blocks = parse_task_failure_blocks(&stderr);
    let mut failed_tasks: Vec<String> = Vec::new();
    let mut seen: FxHashSet<String> = FxHashSet::default();
    for line in stdout.lines().chain(stderr.lines()) {
        let trimmed = line.trim();
        let task = trimmed
            .strip_prefix("> Task ")
            .and_then(|rest| rest.strip_suffix(" FAILED"))
            .or_else(|| {
                trimmed
                    .strip_prefix("Execution failed for task '")
                    .and_then(|rest| rest.split_once('\''))
                    .map(|(task, _)| task)
            });
        if let Some(task) = task
            && seen.insert(task.to_owned())
        {
            failed_tasks.push(task.to_owned());
        }
    }
    let failed_java_compile_count = failed_tasks
        .iter()
        .filter(|task| is_java_compile_task(task))
        .count();
    let mut summary = FailedTaskSummary::default();
    let mut ignored_tasks: Vec<String> = Vec::new();
    for task in &failed_tasks {
        if task == ":vlieGenerate" || task.ends_with(":vlieGenerate") {
            record_vlie_generate_failure(task, outcome);
            summary.generator_failures += 1;
            continue;
        }
        let has_registered_owner = task_owners.contains_key(task);
        if is_user_source_compile_failure(
            task,
            failure_blocks.get(task).map(Vec::as_slice),
            &stdout,
            &stderr,
            has_registered_owner,
            failed_java_compile_count,
        ) {
            summary.ignored_compile_failures += 1;
            ignored_tasks.push(task.clone());
            continue;
        }
        attribute_task_failure(task, task_owners, outcome);
        outcome.record_reason(format!("source generator task {task} failed"));
        summary.generator_failures += 1;
    }
    for dep_task in &ignored_tasks {
        let Some(blocked_owners) = generator_deps.get(dep_task) else {
            continue;
        };
        for owner in blocked_owners {
            if seen.contains(owner) {
                continue;
            }
            attribute_task_failure(owner, task_owners, outcome);
            outcome.record_reason(format!(
                "source generator task {owner} did not run because {dep_task} failed"
            ));
            summary.generator_failures += 1;
        }
    }
    summary
}
