// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Reads what `cargo llvm-cov report` exports: the lines of the LCOV file, and
//! the regions and functions of the JSON file, which LCOV doesn't have.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result};
use serde::Deserialize;

use super::model::{FileCoverage, Files};

#[derive(Deserialize)]
struct Export {
    data: Vec<Data>,
}

#[derive(Deserialize)]
struct Data {
    functions: Vec<Function>,
}

#[derive(Deserialize)]
struct Function {
    count: u64,
    filenames: Vec<String>,
    /// Line and column of the start, the same of the end, the count, the
    /// index of the file, that of an expansion, and the kind.
    regions: Vec<[u64; 8]>,
}

/// The kind of a region that holds code.
pub const CODE: u64 = 0;

/// The path of `file` from `root`, with `/`, or `None` for a file outside.
fn relative(root: &Path, file: &str) -> Option<String> {
    let file = Path::new(file);
    let path = if file.is_absolute() {
        file.strip_prefix(root).ok()?
    } else {
        file
    };
    if path.as_os_str().is_empty()
        || path
            .components()
            .any(|component| !matches!(component, std::path::Component::Normal(_)))
    {
        return None;
    }
    Some(path.to_string_lossy().replace('\\', "/"))
}

fn number(value: u64) -> Result<u32> {
    u32::try_from(value).context("a position that is too large")
}

/// The files below `root` that the two exports name. Whether an empty result
/// says that something wasn't measured is decided where the parts merge.
pub fn read(root: &Path, json: &[u8], lcov: &str) -> Result<Files> {
    let export: Export = serde_json::from_slice(json).context("parsing the JSON export")?;
    let mut files: BTreeMap<String, FileCoverage> = BTreeMap::new();
    let mut current = None;
    for line in lcov.lines() {
        if let Some(file) = line.strip_prefix("SF:") {
            current = relative(root, file);
        } else if line == "end_of_record" {
            current = None;
        } else if let Some(data) = line.strip_prefix("DA:")
            && let Some(file) = &current
        {
            let mut fields = data.split(',');
            let (Some(line), Some(count)) = (fields.next(), fields.next()) else {
                anyhow::bail!("a malformed line of the LCOV file: {data}");
            };
            let line = line
                .parse::<u32>()
                .context("a line number of the LCOV file")?;
            anyhow::ensure!(line > 0, "a zero line number in the LCOV file");
            let hit = count
                .parse::<u64>()
                .context("a line count of the LCOV file")?
                > 0;
            files.entry(file.clone()).or_default().lines.add(line, hit);
        }
    }
    for function in export.data.iter().flat_map(|data| &data.functions) {
        let mut first = None;
        for &[line, column, end_line, end_column, count, file, _, kind] in &function.regions {
            if kind != CODE {
                continue;
            }
            let file = function
                .filenames
                .get(usize::try_from(file)?)
                .context("invalid LLVM region file index")?;
            let Some(file) = relative(root, file) else {
                continue;
            };
            let start = [number(line)?, number(column)?];
            let region = [start[0], start[1], number(end_line)?, number(end_column)?];
            anyhow::ensure!(
                region[0] > 0 && region[2] > 0 && (region[0], region[1]) <= (region[2], region[3]),
                "invalid LLVM region positions"
            );
            first.get_or_insert_with(|| (file.clone(), start));
            files
                .entry(file)
                .or_default()
                .regions
                .add(region, count > 0);
        }
        // The instantiations of a generic function start at one place.
        if let Some((file, start)) = first {
            let functions = &mut files.entry(file).or_default().functions;
            functions.add(start, function.count > 0);
        }
    }
    Ok(files)
}
