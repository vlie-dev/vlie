// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The javac options that switch its lint categories and its doclint groups.

use smol_str::SmolStr;

/// The lint categories a compilation's `-Xlint` options switch, which
/// javac's `Options` records and its root `Lint` reads (ADR-0670). The
/// options accumulate in any order: javac stores each `-Xlint:` value as a
/// set entry, so `-Xlint:all -Xlint:-serial` and `-Xlint:-serial,all` are one
/// setting.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct LintOptions {
    /// Whether `-Xlint` or `-Xlint:all` is given.
    pub all: bool,
    /// Whether `-Xlint:none` is given.
    pub none: bool,
    /// The categories `-Xlint:<category>` names, by their canonical name.
    pub enabled: Vec<SmolStr>,
    /// The categories `-Xlint:-<category>` names, by their canonical name.
    pub disabled: Vec<SmolStr>,
}

/// javac's aliases of a lint category's option name, with the category's
/// own name (`LintCategory`'s `optionList`).
const LINT_ALIASES: &[(&str, &str)] = &[("synchronization", "identity")];

impl LintOptions {
    /// Reads the value of one `-Xlint:` option, a comma-separated list.
    pub(super) fn read(&mut self, value: &str) {
        for item in value.split(',').filter(|i| !i.is_empty()) {
            let canonical = |name: &str| {
                SmolStr::new(
                    LINT_ALIASES
                        .iter()
                        .find(|(alias, _)| *alias == name)
                        .map_or(name, |(_, category)| category),
                )
            };
            match item {
                "all" => self.all = true,
                "none" => self.none = true,
                _ => match item.strip_prefix('-') {
                    Some(name) => self.disabled.push(canonical(name)),
                    None => self.enabled.push(canonical(item)),
                },
            }
        }
    }

    /// Whether javac enables the lint `category` under these options, in a
    /// compilation at `release` that enables preview features or not
    /// (`preview`). javac's root `Lint` starts from every category under
    /// `-Xlint` or `-Xlint:all`, from none under `-Xlint:none` and from its
    /// defaults otherwise (`vlie_diagnostics::javac_default_lint`), then adds each
    /// category an `-Xlint:<category>` names and removes each one only an
    /// `-Xlint:-<category>` names (`Lint.initializeRootIfNeeded`). The
    /// `options` warnings are reported outside `Lint`, by `Arguments` and
    /// `Modules`, unless `Options.isLintDisabled` says the category is off:
    /// under `-Xlint:none` or `-Xlint:-options`. The `path` warnings come
    /// from the file manager's `Locations`, which reports them only where
    /// `Options.isLintSet("path")` holds: `-Xlint:path`, or `-Xlint` or
    /// `-Xlint:all` without `-Xlint:-path`.
    pub fn enables(&self, category: &str, release: vlie_core::JavaVersion, preview: bool) -> bool {
        let named = |list: &[SmolStr]| list.iter().any(|c| c == category);
        if category == "options" {
            return !self.none && !named(&self.disabled);
        }
        if category == "path" {
            return named(&self.enabled) || (self.all && !named(&self.disabled));
        }
        if named(&self.enabled) {
            return true;
        }
        if named(&self.disabled) {
            return false;
        }
        if self.all {
            return true;
        }
        !self.none && vlie_diagnostics::javac_default_lint(category, release, preview)
    }
}

/// The `-Xdoclint` options of one compilation, which javac hands its doclint
/// as `-Xmsgs` and `-Xmsgs:<value>` (`Arguments.getDocLintOpts`), in order
/// (ADR-0675).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct DoclintOptions {
    /// Whether `-Xdoclint` is given, which enables every group for every
    /// access level.
    pub bare: bool,
    /// The value of each `-Xdoclint:` option, a comma-separated list of
    /// `[-]group[/access]` entries, `all` and `none` among the groups.
    pub custom: Vec<SmolStr>,
    /// Package selectors from `-Xdoclint/package:`, accumulated in order.
    pub packages: Vec<SmolStr>,
}

/// doclint's access levels, from the most to the least restricted
/// (`jdk.javadoc.internal.tool.AccessLevel`).
const DOCLINT_ACCESS: [&str; 4] = ["private", "package", "protected", "public"];

impl DoclintOptions {
    /// Whether a package is included by the accumulated javac selectors.
    /// Javac converts selectors to whole-package regexes by escaping dots and
    /// translating a final `*` to `.+` (`MatchingUtils`). Its valid Java
    /// identifiers may also contain `$`, which it leaves as a regex anchor.
    fn includes_package(&self, package: &str) -> bool {
        let matches = |selector: &str| {
            if selector == "*" {
                return true;
            }
            // Of the characters allowed in a selector's identifiers, only
            // `$` is a regex metacharacter. In a package name (which contains
            // no line terminator) it anchors at the end. Any literal after
            // that anchor, including a descendant suffix, cannot match.
            if let Some((prefix, anchors)) = selector.split_once('$') {
                return anchors.chars().all(|c| c == '$') && package == prefix;
            }
            selector == package
                || selector.strip_suffix(".*").is_some_and(|prefix| {
                    package
                        .strip_prefix(prefix)
                        .and_then(|suffix| suffix.strip_prefix('.'))
                        .is_some_and(|descendant| !descendant.is_empty())
                })
        };
        let mut has_inclusion = false;
        let mut included = false;
        for selector in self.package_selectors() {
            if let Some(excluded) = selector.strip_prefix('-') {
                if matches(excluded) {
                    return false;
                }
            } else {
                has_inclusion = true;
                included |= matches(selector);
            }
        }
        included || !has_inclusion
    }

    fn package_selectors(&self) -> impl Iterator<Item = &str> {
        self.packages
            .iter()
            .flat_map(|value| value.split(','))
            .filter(|selector| !selector.is_empty() && *selector != "-")
    }

    /// Whether javac enables this group at every access level in `package`.
    pub fn enables_in_package(&self, group: &str, package: &str) -> bool {
        self.enables_for_file(group, || Some(package))
    }

    /// The group decision for a source file. Resolve its declared package
    /// only if the compiler options select packages.
    pub fn enables_for_file<P: AsRef<str>>(
        &self,
        group: &str,
        package: impl FnOnce() -> Option<P>,
    ) -> bool {
        if !self.enables_at_all_access_levels(group) {
            return false;
        }
        if self.package_selectors().next().is_none() {
            return true;
        }
        package().is_some_and(|package| self.includes_package(package.as_ref()))
    }

    /// Whether doclint checks the comments of declarations at every access
    /// level for messages of `group`, `syntax`, `missing` or `reference`:
    /// javac runs
    /// doclint only when an option enables it and the options aren't
    /// `-Xdoclint:none` alone (`Arguments.getDocLintOpts`), and then
    /// `Messages.Options.isEnabled` decides each group and access level from
    /// the entries in order, a later entry for a name replacing an earlier
    /// one. A group enabled only for some access levels counts as off,
    /// because the checks do not distinguish a declaration's access.
    pub fn enables_at_all_access_levels(&self, group: &str) -> bool {
        if !self.bare && self.custom.iter().all(|v| v.trim() == "none") {
            return false;
        }
        // `Messages.Options.map`: an entry's name to its access level's
        // index in `DOCLINT_ACCESS`.
        let mut map: Vec<(String, usize)> = Vec::new();
        fn put(map: &mut Vec<(String, usize)>, name: &str, access: usize) {
            map.retain(|(n, _)| n != name);
            map.push((name.to_string(), access));
        }
        if self.bare {
            put(&mut map, "all", 0);
        }
        for entry in self.custom.iter().flat_map(|v| v.split(',')) {
            let entry = entry.trim().to_lowercase();
            if entry.is_empty() || entry == "stats" {
                continue;
            }
            let (name, access) = match entry.split_once('/') {
                Some((name, access)) => {
                    let Some(level) = DOCLINT_ACCESS.iter().position(|a| *a == access) else {
                        return false;
                    };
                    (name.to_string(), level)
                }
                // A bare negated entry is `PUBLIC`, any other `PRIVATE`.
                None if entry.starts_with('-') => (entry.clone(), 3),
                None => (entry.clone(), 0),
            };
            put(&mut map, &name, access);
        }
        if map.is_empty() {
            put(&mut map, "all", 2);
        }
        let get = |name: &str| map.iter().find(|(n, _)| n == name).map(|(_, a)| *a);
        let enabled_at = |access: usize| {
            if get(group).is_some_and(|al| access >= al) {
                return true;
            }
            match get("all") {
                Some(al) if access >= al => {
                    get(&format!("-{group}")).is_none_or(|not| access > not)
                }
                _ => false,
            }
        };
        (0..DOCLINT_ACCESS.len()).all(enabled_at)
    }
}
