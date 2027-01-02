// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Slot-by-slot JVM descriptor parsing and class-consistent package-relocation
//! matching for `@kotlin.Metadata` member reconciliation.

use std::rc::Rc;

use rustc_hash::FxHashMap;
use smol_str::SmolStr;

/// Consume one JVM field, parameter, or return descriptor token from `s`,
/// returning `(token, rest)`.
pub(super) fn next_descriptor_token(s: &str) -> Option<(&str, &str)> {
    let bytes = s.as_bytes();
    let mut i = 0;
    while bytes.get(i) == Some(&b'[') {
        i += 1;
    }
    match *bytes.get(i)? {
        b'L' => {
            let semi = s[i + 1..].find(';')?;
            if semi == 0 {
                return None;
            }
            let end = i + 1 + semi + 1;
            Some((&s[..end], &s[end..]))
        }
        b'Z' | b'B' | b'C' | b'S' | b'I' | b'J' | b'F' | b'D' => {
            let end = i + 1;
            Some((&s[..end], &s[end..]))
        }
        b'V' if i == 0 => Some((&s[..1], &s[1..])),
        _ => None,
    }
}

/// A descriptor's shape retains every token except relocatable package
/// names. Shape equality pairs the package slots, including the return
/// type, without tokenizing either side again for another overload.
pub struct MethodDescriptor {
    /// Number of parameter types.
    pub arity: usize,
    /// Descriptor with relocatable package names removed.
    pub shape: SmolStr,
    packages: Vec<SmolStr>,
}

/// Parse the structural descriptor and relocation slots of one JVM method.
fn parse_method_descriptor(desc: &str) -> Option<MethodDescriptor> {
    // A JVM descriptor fits a CONSTANT_Utf8 and has at most 255
    // parameter slots. Metadata can supply a much larger string.
    if desc.len() > usize::from(u16::MAX) {
        return None;
    }
    let mut rest = desc.strip_prefix('(')?;
    let mut arity = 0;
    let mut shape = String::new();
    let mut packages = Vec::new();
    loop {
        let returning = rest.starts_with(')');
        if returning {
            shape.push(')');
            rest = &rest[1..];
        }
        let (token, next) = next_descriptor_token(rest)?;
        if let Some((dims, class)) = class_internal_name(token) {
            let (package, simple) = split_internal_name(class);
            packages.push(SmolStr::new(package));
            if is_jdk_package(package) {
                shape.push_str(token);
            } else {
                shape.push_str(&token[..dims + 1]);
                shape.push_str(simple);
                shape.push(';');
            }
        } else {
            shape.push_str(token);
        }
        if returning {
            return next.is_empty().then(|| MethodDescriptor {
                arity,
                shape: SmolStr::new(shape),
                packages,
            });
        }
        if token == "V" || arity == 255 {
            return None;
        }
        arity += 1;
        rest = next;
    }
}

/// Split a JVM internal class name (`a/b/Outer$Inner`) into `(package, class)`.
fn split_internal_name(cls: &str) -> (&str, &str) {
    cls.rsplit_once('/').unwrap_or(("", cls))
}

/// Whether `pkg` is a core JDK `java.*` package, which relocators never move.
fn is_jdk_package(pkg: &str) -> bool {
    pkg == "java" || pkg.starts_with("java/")
}

/// Strip array dimensions and `L...;` framing from a class descriptor token.
fn class_internal_name(token: &str) -> Option<(usize, &str)> {
    let dims = token.bytes().take_while(|&b| b == b'[').count();
    let cls = token[dims..].strip_prefix('L')?.strip_suffix(';')?;
    Some((dims, cls))
}

/// Whether two `(meta_pkg -> actual_pkg)` mappings are mutually consistent:
/// an identical source package always maps to the same target package, and a
/// relocated package maps every subpackage under it with the same replacement.
fn packages_consistent(p1: &str, q1: &str, p2: &str, q2: &str) -> bool {
    if p1 == p2 {
        return q1 == q2;
    }
    if !p1.is_empty()
        && p1 != q1
        && let Some(suffix) = p2.strip_prefix(p1).and_then(|s| s.strip_prefix('/'))
    {
        return q2.strip_prefix(q1).and_then(|s| s.strip_prefix('/')) == Some(suffix);
    }
    if !p2.is_empty()
        && p2 != q2
        && let Some(suffix) = p1.strip_prefix(p2).and_then(|s| s.strip_prefix('/'))
    {
        return q1.strip_prefix(q2).and_then(|s| s.strip_prefix('/')) == Some(suffix);
    }
    true
}

/// Class-scoped package relocation table built as metadata members are paired
/// with bytecode members.
///
/// Tracks `meta_pkg -> actual_pkg` across exact and relocated matches so both
/// prefix-prepend (`orig/pkg` -> `shaded/orig/pkg`) and prefix-replacement
/// (`orig/pkg` -> `shaded/pkg`) relocations are handled uniformly while
/// rejecting inconsistent mappings across slots or members of the same class.
#[derive(Default)]
pub struct RelocationMap {
    packages: FxHashMap<SmolStr, SmolStr>,
    methods: FxHashMap<SmolStr, Option<Rc<MethodDescriptor>>>,
}

impl RelocationMap {
    /// Parses `desc` once and returns the cached [`MethodDescriptor`] handle
    /// for subsequent lookups within the same class.
    pub fn method(&mut self, desc: &SmolStr) -> Option<Rc<MethodDescriptor>> {
        self.methods
            .entry(desc.clone())
            .or_insert_with(|| parse_method_descriptor(desc).map(Rc::new))
            .clone()
    }

    /// Record identity mappings for every class in an exact match.
    pub(super) fn record_exact_method(&mut self, desc: &SmolStr) {
        if let Some(method) = self.method(desc) {
            for pkg in &method.packages {
                self.packages
                    .entry(pkg.clone())
                    .or_insert_with(|| pkg.clone());
            }
        }
    }

    /// Record an identity mapping (`pkg -> pkg`) for a class field descriptor.
    pub(super) fn record_exact_field(&mut self, desc: &str) {
        let Some((_, cls)) = class_internal_name(desc) else {
            return;
        };
        let (pkg, _) = split_internal_name(cls);
        self.packages
            .entry(SmolStr::new(pkg))
            .or_insert_with(|| SmolStr::new(pkg));
    }

    /// Commit pending `(meta_pkg, actual_pkg)` pairs from an accepted match.
    pub(super) fn commit(&mut self, pending: Vec<(SmolStr, SmolStr)>) {
        for (meta_pkg, actual_pkg) in pending {
            self.packages.entry(meta_pkg).or_insert(actual_pkg);
        }
    }

    /// Check one field/parameter/return descriptor slot under relocation.
    fn check_field(&self, meta: &str, actual: &str, pending: &mut Vec<(SmolStr, SmolStr)>) -> bool {
        if meta == actual {
            if let Some((_, cls)) = class_internal_name(meta) {
                let (pkg, _) = split_internal_name(cls);
                return self.check_package_pair(pkg, pkg, pending);
            }
            return true;
        }
        let (Some((meta_dims, meta_cls)), Some((actual_dims, actual_cls))) =
            (class_internal_name(meta), class_internal_name(actual))
        else {
            return false;
        };
        if meta_dims != actual_dims {
            return false;
        }
        let (meta_pkg, meta_simple) = split_internal_name(meta_cls);
        let (actual_pkg, actual_simple) = split_internal_name(actual_cls);
        if meta_simple != actual_simple {
            return false;
        }
        if is_jdk_package(meta_pkg) || is_jdk_package(actual_pkg) {
            return false;
        }
        self.check_package_pair(meta_pkg, actual_pkg, pending)
    }

    fn check_package_pair(
        &self,
        meta_pkg: &str,
        actual_pkg: &str,
        pending: &mut Vec<(SmolStr, SmolStr)>,
    ) -> bool {
        for (p, q) in &self.packages {
            if !packages_consistent(p.as_str(), q.as_str(), meta_pkg, actual_pkg) {
                return false;
            }
        }
        for (p, q) in pending.iter() {
            if !packages_consistent(p.as_str(), q.as_str(), meta_pkg, actual_pkg) {
                return false;
            }
        }
        if !self.packages.contains_key(meta_pkg)
            && !pending.iter().any(|(p, _)| p.as_str() == meta_pkg)
        {
            pending.push((SmolStr::new(meta_pkg), SmolStr::new(actual_pkg)));
        }
        true
    }

    /// Compare one field descriptor slot against a bytecode field descriptor.
    pub(super) fn match_field(&self, meta: &str, actual: &str) -> Option<Vec<(SmolStr, SmolStr)>> {
        let mut pending = Vec::new();
        self.check_field(meta, actual, &mut pending)
            .then_some(pending)
    }

    /// Candidates already share a shape. Only package consistency
    /// depends on earlier matches in the same class.
    pub(super) fn match_method(
        &self,
        meta: &MethodDescriptor,
        actual: &MethodDescriptor,
    ) -> Option<Vec<(SmolStr, SmolStr)>> {
        let mut pending = Vec::new();
        for (m, a) in meta.packages.iter().zip(&actual.packages) {
            if !self.check_package_pair(m, a, &mut pending) {
                return None;
            }
        }
        Some(pending)
    }
}
