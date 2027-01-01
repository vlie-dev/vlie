// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Suggestions for a misspelled name.

/// The one of `known` with the fewest edits from `name`, ignoring case, the
/// first of equals, or `None` when `known` is empty.
pub fn closest_name<S: AsRef<str>>(name: &str, known: impl IntoIterator<Item = S>) -> Option<S> {
    let name = name.to_lowercase();
    known
        .into_iter()
        .min_by_key(|candidate| distance(&name, &candidate.as_ref().to_lowercase()))
}

/// The Levenshtein distance.
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.chars().enumerate() {
        let mut diagonal = i;
        row[0] = i + 1;
        for (j, &y) in b.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = (diagonal + usize::from(x != y))
                .min(above + 1)
                .min(row[j] + 1);
            diagonal = above;
        }
    }
    row[b.len()]
}

#[cfg(test)]
mod tests {
    use super::closest_name;

    #[test]
    fn picks_the_fewest_edits_and_the_first_of_equals() {
        assert_eq!(closest_name("Stlye", ["security", "style"]), Some("style"));
        assert_eq!(closest_name("ac", ["ab", "ad"]), Some("ab"));
        assert_eq!(closest_name("a", <[&str; 0]>::default()), None);
    }
}
