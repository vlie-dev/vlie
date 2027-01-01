// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The availability levels in the code are the ones the record names, with
//! one model for every specification (REQ-9891).
//!
//! Check both Rust paths in prose and bare names in availability tables.

use std::path::Path;

use vlie_salsa::AvailabilityLevel;

/// The levels' names, in the order the level rises (REQ-9910).
const LEVELS: [&str; 4] = ["Lexical", "OpenFilesParsed", "FullyParsed", "FullSemantic"];

/// Names of levels that no longer exist, which no specification may use.
const RETIRED: [&str; 3] = ["DietParsing", "StubsLoaded", "AvailabilityLevel::Parsing"];

#[test]
fn enum_has_the_four_levels_in_rising_order() {
    let levels = [
        AvailabilityLevel::Lexical,
        AvailabilityLevel::OpenFilesParsed,
        AvailabilityLevel::FullyParsed,
        AvailabilityLevel::FullSemantic,
    ];
    for (byte, level) in levels.iter().enumerate() {
        assert_eq!(level.as_u8() as usize, byte);
        let name = match level {
            AvailabilityLevel::Lexical => "Lexical",
            AvailabilityLevel::OpenFilesParsed => "OpenFilesParsed",
            AvailabilityLevel::FullyParsed => "FullyParsed",
            AvailabilityLevel::FullSemantic => "FullSemantic",
        };
        assert_eq!(name, LEVELS[byte]);
        assert_eq!(format!("{level:?}"), name);
    }
    assert!(levels.windows(2).all(|pair| pair[0] < pair[1]));
}

/// What `text` names wrong about the levels: each `AvailabilityLevel::`
/// path to a level that doesn't exist, and each availability table whose
/// level column isn't the four levels, each once, in rising order.
fn level_errors(text: &str) -> Vec<String> {
    let mut errors = Vec::new();
    for reference in text.split("AvailabilityLevel::").skip(1) {
        let name = reference
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .next()
            .unwrap_or_default();
        if !LEVELS.contains(&name) {
            errors.push(format!("names an unknown level `{name}`"));
        }
    }
    // The parser's specifications have tables headed "Level" too, of
    // precedence levels: a table headed "Level" is an availability table
    // when a row names one of the four.
    let lines: Vec<_> = text.lines().map(str::trim).collect();
    for table in lines.split(|line| !line.starts_with('|')) {
        let mut column = table
            .iter()
            .filter_map(|line| line.split('|').nth(1))
            .map(|cell| cell.trim().trim_matches('`'));
        let header = column.next();
        let rows: Vec<&str> = column.skip(1).collect();
        let availability = matches!(header, Some("Availability" | "Availability level"))
            || (header == Some("Level") && rows.iter().any(|row| LEVELS.contains(row)));
        if availability && rows != LEVELS {
            errors.push(format!(
                "has an availability table of {rows:?}, not {LEVELS:?}"
            ));
        }
    }
    errors
}

/// A table of the four levels in order passes; one with an extra, a
/// missing, a misspelled or a reordered level fails, and a precedence
/// table headed "Level" is no availability table.
#[test]
fn availability_tables_list_the_four_levels_in_order() {
    let table = |rows: &[&str]| {
        let mut text = String::from("| Level | Features |\n| --- | --- |\n");
        for row in rows {
            text.push_str(&format!("| `{row}` | some |\n"));
        }
        text
    };
    assert!(level_errors(&table(&LEVELS)).is_empty());
    let extra = [
        "Lexical",
        "OpenFilesParsed",
        "FullyParsed",
        "IndexReady",
        "FullSemantic",
    ];
    let missing = ["Lexical", "FullyParsed", "FullSemantic"];
    let misspelled = ["Lexical", "OpenFilesParsed", "FullyParsed", "FullSemantics"];
    let reordered = ["Lexical", "FullyParsed", "OpenFilesParsed", "FullSemantic"];
    for rows in [&extra[..], &missing, &misspelled, &reordered] {
        assert_eq!(level_errors(&table(rows)).len(), 1, "{rows:?}");
    }
    let precedence = "| Level | Operators |\n| --- | --- |\n| Additive | + |\n";
    assert!(level_errors(precedence).is_empty());
    assert_eq!(
        level_errors("`AvailabilityLevel::IndexReady`"),
        ["names an unknown level `IndexReady`"]
    );
}

#[test]
fn specifications_name_only_the_four_levels() {
    let specs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../project/specs");
    let mut offenders = Vec::new();
    for entry in std::fs::read_dir(&specs).expect("project/specs exists") {
        let path = entry.expect("readable directory entry").path();
        if path.extension().is_none_or(|ext| ext != "md") {
            continue;
        }
        let text = std::fs::read_to_string(&path).expect("readable specification");
        for error in level_errors(&text) {
            offenders.push(format!("{} {error}", path.display()));
        }
        for retired in RETIRED {
            if text.contains(retired) {
                offenders.push(format!("{} names `{retired}`", path.display()));
            }
        }
    }
    assert!(offenders.is_empty(), "{}", offenders.join("\n"));
}
