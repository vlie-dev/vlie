// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which source files a build generates rather than a person writes.

/// Directories under a build-output root that hold *generated source*, not
/// build artifacts, each as `/`-separated components with a trailing `/`.
///
/// `target/` and `build/` are build output, but `target/classes` is compiled
/// output while `target/generated-sources/` is source: a project that uses
/// JavaCC, ANTLR, protobuf, JOOQ or an annotation processor needs those files
/// indexed, and their hard compilation errors reported.
pub const GENERATED_SOURCE_DIRS: &[&str] = &[
    "target/generated-sources/",
    "target/generated-test-sources/",
    "build/generated/",
    "build/generated-src/",
];

/// Whether `path` lies under one of the [`GENERATED_SOURCE_DIRS`].
///
/// The match is by whole path components, so `mytarget/generated-sources/`
/// is not generated source, and a `\` separator counts as `/`, so the rule
/// holds on Windows.
pub fn is_generated_source_path(path: &str) -> bool {
    let text;
    let path = if path.contains('\\') {
        text = path.replace('\\', "/");
        text.as_str()
    } else {
        path
    };
    GENERATED_SOURCE_DIRS.iter().any(|dir| {
        path.starts_with(dir)
            || path
                .match_indices(dir)
                .any(|(at, _)| path.as_bytes()[at - 1] == b'/')
    })
}

/// Whether a generated-source directory can lie at or under the directory
/// `dir`, written with a trailing separator: `dir` is inside one, or ends in
/// a leading part of one, as `…/target/` and `…/target/generated-sources/`
/// do.
pub fn may_hold_generated_source(dir: &str) -> bool {
    let text = dir.replace('\\', "/");
    is_generated_source_path(&text)
        || GENERATED_SOURCE_DIRS.iter().any(|generated| {
            generated
                .match_indices('/')
                .map(|(end, _)| &generated[..=end])
                .any(|lead| text == lead || text.ends_with(&format!("/{lead}")))
        })
}
