// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Maven range syntax is shared, but artifact and JDK versions sort differently.

/// Compare both endpoints of each interval with the same ordering as the candidate.
pub fn meets<'a, T: Ord>(
    version: &'a str,
    requirement: &'a str,
    key: impl Fn(&'a str) -> T,
) -> bool {
    let requirement = requirement.trim();
    let have = key(version.trim());
    if !requirement.starts_with(['[', '(']) {
        return have == key(requirement);
    }
    let mut rest = requirement;
    while let Some(start) = rest.find(['[', '(']) {
        let Some(end) = rest[start..].find([']', ')']).map(|e| start + e) else {
            return false;
        };
        let (open, close) = (&rest[start..=start], &rest[end..=end]);
        let inner = &rest[start + 1..end];
        let (low, high) = inner.split_once(',').unwrap_or((inner, inner));
        let above = low.trim().is_empty() || {
            let low = key(low.trim());
            if open == "[" { have >= low } else { have > low }
        };
        let below = high.trim().is_empty() || {
            let high = key(high.trim());
            if close == "]" {
                have <= high
            } else {
                have < high
            }
        };
        if above && below {
            return true;
        }
        rest = &rest[end + 1..];
    }
    false
}

// Maven's qualifier order, with the unqualified release between snapshots
// and service packs. Unrecognized qualifiers follow the known ones.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Qualifier {
    Alpha,
    Beta,
    Milestone,
    Candidate,
    Snapshot,
    Release,
    ServicePack,
    Other(String),
}

// Compare significant digit counts before the digits so even a component
// larger than a machine integer sorts numerically.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Number<'a>(usize, &'a str);

fn number(part: &str) -> Number<'_> {
    let digits = part.trim_start_matches('0');
    Number(digits.len(), digits)
}

fn artifact_key(version: &str) -> (Vec<Number<'_>>, Qualifier, Number<'_>) {
    let end = version
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(version.len());
    let mut numbers: Vec<_> = version[..end].split('.').map(number).collect();
    while numbers.last() == Some(&number("0")) {
        numbers.pop();
    }

    let suffix = version[end..].trim_start_matches('-');
    let name = suffix.trim_end_matches(|c: char| c.is_ascii_digit());
    let revision = number(&suffix[name.len()..]);
    let qualifier = match name
        .trim_end_matches(['.', '-'])
        .to_ascii_lowercase()
        .as_str()
    {
        "alpha" | "a" => Qualifier::Alpha,
        "beta" | "b" => Qualifier::Beta,
        "milestone" | "m" => Qualifier::Milestone,
        "rc" | "cr" => Qualifier::Candidate,
        "snapshot" => Qualifier::Snapshot,
        "" | "ga" | "final" | "release" => Qualifier::Release,
        "sp" => Qualifier::ServicePack,
        other => Qualifier::Other(other.to_owned()),
    };
    (numbers, qualifier, revision)
}

pub fn artifact_in_range(version: &str, range: &str) -> bool {
    meets(version, range, artifact_key)
}

