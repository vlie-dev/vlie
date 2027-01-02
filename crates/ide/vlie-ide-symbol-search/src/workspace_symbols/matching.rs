// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Scoring and linear-time camel-case/abbreviation matching for workspace
//! symbol search.

pub(super) const TYPO_SCORE: u32 = 100;

/// How well `name` matches: exact, an abbreviation by the query's capitals,
/// prefix, camel-case humps, substring and subsequence in that order, a
/// case-sensitive match a step above its case-insensitive one, and a typo
/// match last. The abbreviation outranks a prefix because a user who types
/// `AD` means `AbstractDeserializer`, not `ADMIN` (REQ-1344).
pub fn score(name: &str, query: &str, lowered: &str) -> u32 {
    let case = u32::from(name.starts_with(query));
    if name.is_ascii() && query.is_ascii() {
        if name.eq_ignore_ascii_case(lowered) {
            return 1000 + case;
        }
        // Typo-only ASCII matches cannot match a prefix or any run of humps.
        if !is_subsequence_ascii(lowered.as_bytes(), name.as_bytes()) {
            return TYPO_SCORE;
        }
        if abbreviation_matches(name, query) {
            return 900;
        }
        if name.len() >= lowered.len()
            && name.as_bytes()[..lowered.len()].eq_ignore_ascii_case(lowered.as_bytes())
        {
            return 800 + case;
        }
        if camel_case_matches(name, query) {
            return 600;
        }
        if contains_ascii_ci(name.as_bytes(), lowered.as_bytes()) {
            return 500;
        }
        return 300;
    }
    let name_lower = name.to_lowercase();
    if name_lower == lowered {
        return 1000 + case;
    }
    // Typo-only ASCII matches cannot match a prefix or any run of humps.
    if name.is_ascii() && !is_subsequence(lowered, &name_lower) {
        return TYPO_SCORE;
    }
    if abbreviation_matches(name, query) {
        return 900;
    }
    if name_lower.starts_with(lowered) {
        return 800 + case;
    }
    if camel_case_matches(name, query) {
        return 600;
    }
    if name_lower.contains(lowered) {
        return 500;
    }
    if is_subsequence(lowered, &name_lower) {
        return 300;
    }
    TYPO_SCORE
}

fn is_subsequence(needle: &str, hay: &str) -> bool {
    let mut hay = hay.chars();
    needle.chars().all(|c| hay.any(|h| h == c))
}

fn is_subsequence_ascii(lowered_needle: &[u8], hay: &[u8]) -> bool {
    let mut hay = hay.iter();
    lowered_needle
        .iter()
        .all(|&n| hay.any(|&h| h.to_ascii_lowercase() == n))
}

fn contains_ascii_ci(hay: &[u8], lowered_needle: &[u8]) -> bool {
    if lowered_needle.is_empty() {
        return true;
    }
    hay.windows(lowered_needle.len())
        .any(|window| window.eq_ignore_ascii_case(lowered_needle))
}

/// Whether `query` spells a prefix of each of a run of `name`'s humps, from
/// the first: `NPE` and `NuPoEx` both match `NullPointerException`.
///
/// Folds the complete hump text and query with Unicode lowercase, then uses
/// the Z-algorithm and a linear farthest-reach sweep per hump so each hump
/// takes O(|hump| + |query|) time without rescanning suffixes.
pub fn camel_case_matches(name: &str, query: &str) -> bool {
    let query_lower: Vec<char> = query.to_lowercase().chars().collect();
    let q_len = query_lower.len();
    if q_len == 0 {
        return false;
    }
    let humps = humps(name);
    let mut reachable = vec![false; q_len + 1];
    let mut next = vec![false; q_len + 1];
    reachable[0] = true;
    let mut hump_lower: Vec<char> = Vec::new();
    let mut z_hump: Vec<usize> = Vec::new();
    for hump in &humps {
        hump_lower.clear();
        hump_lower.extend(hump.to_lowercase().chars());
        let h_len = hump_lower.len();
        if h_len == 0 {
            return false;
        }
        // Build the Z-array of `hump_lower` in O(|hump|).
        z_hump.clear();
        z_hump.resize(h_len, 0);
        let (mut l, mut r) = (0usize, 0usize);
        for i in 1..h_len {
            let mut z = if i < r { z_hump[i - l].min(r - i) } else { 0 };
            while i + z < h_len && hump_lower[z] == hump_lower[i + z] {
                z += 1;
            }
            z_hump[i] = z;
            if i + z > r {
                l = i;
                r = i + z;
            }
        }
        // Sweep `query_lower` with a Z-box to find LCP(hump_lower, query_lower[i..])
        // and advance the reachable prefix boundary in O(|query|).
        next.fill(false);
        let (mut l, mut r) = (0usize, 0usize);
        let mut farthest = 0usize;
        let mut any = false;
        for i in 0..q_len {
            let mut match_len = if i < r {
                let offset = i - l;
                if offset < h_len {
                    z_hump[offset].min(r - i)
                } else {
                    0
                }
            } else {
                0
            };
            while match_len < h_len
                && i + match_len < q_len
                && hump_lower[match_len] == query_lower[i + match_len]
            {
                match_len += 1;
            }
            if i + match_len > r {
                l = i;
                r = i + match_len;
            }
            if reachable[i] && match_len > 0 {
                farthest = farthest.max(i + match_len);
                if farthest == q_len {
                    return true;
                }
            }
            let k = i + 1;
            if k <= farthest {
                next[k] = true;
                any = true;
            }
        }
        if !any {
            return false;
        }
        std::mem::swap(&mut reachable, &mut next);
    }
    false
}

/// Whether `query` starts with a capital and holds two or more, and each
/// capital with the letters after it spells a prefix of one of `name`'s
/// humps, in order from the first: `AD` and `AbDe` match
/// `AbstractDeserializer`, and `AD` doesn't match `ADMIN`, one hump.
fn abbreviation_matches(name: &str, query: &str) -> bool {
    let mut chars = query.chars();
    if !chars.next().is_some_and(char::is_uppercase) || !chars.any(char::is_uppercase) {
        return false;
    }
    let mut parts: Vec<&str> = Vec::new();
    let mut start: Option<usize> = None;
    for (byte_idx, c) in query.char_indices() {
        if c.is_uppercase() {
            if let Some(prev) = start {
                parts.push(&query[prev..byte_idx]);
            }
            start = Some(byte_idx);
        } else if start.is_none() {
            return false;
        }
    }
    if let Some(prev) = start {
        parts.push(&query[prev..]);
    }
    let humps = humps(name);
    parts.len() >= 2
        && parts.len() <= humps.len()
        && parts.iter().zip(&humps).all(|(part, hump)| {
            hump.chars().next() == part.chars().next()
                && hump.to_lowercase().starts_with(&part.to_lowercase())
        })
}

/// `name` split where a capital letter, a digit run or an underscore
/// starts a new word.
pub fn humps(name: &str) -> Vec<&str> {
    let mut out: Vec<&str> = Vec::new();
    let mut previous: Option<char> = None;
    let mut start: Option<usize> = None;
    let mut end = 0usize;
    for (byte_idx, c) in name.char_indices() {
        if c == '_' || c == '$' {
            if let Some(s) = start.take() {
                out.push(&name[s..end]);
            }
            previous = None;
            continue;
        }
        let starts = match previous {
            None => true,
            Some(p) => {
                (c.is_uppercase() && !p.is_uppercase())
                    || (c.is_ascii_digit() != p.is_ascii_digit())
            }
        };
        if starts {
            if let Some(s) = start.take() {
                out.push(&name[s..end]);
            }
            start = Some(byte_idx);
        }
        end = byte_idx + c.len_utf8();
        previous = Some(c);
    }
    if let Some(s) = start {
        out.push(&name[s..end]);
    }
    out
}
