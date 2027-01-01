// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin options and directed source-set visibility for a compilation view.

use std::sync::Arc;

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
pub use vlie_compiler_options::{KotlinPluginConfig, KotlincOptions};
use vlie_core::{FileId, JavaNullabilitySettings, KotlinVersion, KotlincChange, TargetPlatform};

use crate::{Db, SourceFile};

/// Kotlin invocation of the file's own compilation.
pub fn kotlinc_options_of(db: &dyn Db, file: FileId) -> Option<Arc<KotlincOptions>> {
    let table = db.file_compilations()?;
    compilation_options(db, table, file)
}

/// Effective Kotlin API version for `file`: `-api-version` from its
/// compilation's kotlinc invocation when set, else its Kotlin language
/// version (kotlinc's default).
pub fn kotlin_api_version(db: &dyn Db, file: FileId) -> KotlinVersion {
    kotlinc_options_of(db, file)
        .and_then(|options| options.api_version)
        .unwrap_or_else(|| crate::resolve_target_versions(db, file).kotlin)
}

/// Effective Java nullability annotation settings for `file`'s compilation.
/// Inference asks for them at each Java member a Kotlin file reads, so a file
/// in the database reads the compiler's options once.
pub fn java_nullability_settings_of(db: &dyn Db, file: FileId) -> Arc<JavaNullabilitySettings> {
    match db.lookup_file(file) {
        Some(source) => source_java_nullability_settings(db, source),
        None => Arc::new(read_java_nullability_settings(db, file)),
    }
}

#[salsa::tracked(returns(clone))]
fn source_java_nullability_settings(
    db: &dyn Db,
    source: SourceFile,
) -> Arc<JavaNullabilitySettings> {
    Arc::new(read_java_nullability_settings(db, source.file_id(db)))
}

fn read_java_nullability_settings(db: &dyn Db, file: FileId) -> JavaNullabilitySettings {
    let versions = crate::resolve_target_versions(db, file);
    let settings = match kotlinc_options_of(db, file) {
        Some(options) => options.java_nullability_settings(versions.kotlin),
        None => JavaNullabilitySettings::for_version(versions.kotlin),
    };
    JavaNullabilitySettings {
        mutability_annotations: versions.kotlinc_has(KotlincChange::JavaMutabilityAnnotations),
        jakarta_annotations: versions.kotlinc_has(KotlincChange::JakartaAnnotations),
        vertx_annotations: versions.kotlinc_has(KotlincChange::VertxAnnotations),
        agreeing_scope_defaults: versions.kotlinc_has(KotlincChange::JavaScopeDefaults),
        ..settings
    }
}

/// Annotation FQNs configured for the `sam-with-receiver` compiler plugin on
/// `file`'s compilation.
pub fn sam_with_receiver_annotations_of(db: &dyn Db, file: FileId) -> Vec<SmolStr> {
    kotlinc_options_of(db, file)
        .map(|options| {
            options
                .sam_with_receiver_annotations()
                .map(SmolStr::new)
                .collect()
        })
        .unwrap_or_default()
}

#[salsa::tracked(returns(clone))]
fn compilation_options(
    db: &dyn Db,
    table: crate::FileCompilations,
    file: FileId,
) -> Option<Arc<KotlincOptions>> {
    table
        .compilations(db)
        .get(table.by_file(db).get(&file)?)?
        .kotlinc
        .clone()
}

/// Unassigned sources follow the conventional JVM defaults.
pub fn target_platform_of(db: &dyn Db, file: FileId) -> TargetPlatform {
    db.file_compilations()
        .and_then(|table| {
            table
                .compilations(db)
                .get(table.by_file(db).get(&file)?)
                .map(|c| c.target_platform)
        })
        .unwrap_or_default()
}

/// A compilation inherits the direct friends of every source set it refines.
/// An ordinary dependency or a friend's friend confers no such access.
pub fn can_read_internal(db: &dyn Db, from: FileId, owner: FileId) -> bool {
    if let Some(table) = db.file_compilations()
        && let (Some(from), Some(owner)) =
            (table.by_file(db).get(&from), table.by_file(db).get(&owner))
    {
        return can_read_internal_from(db, from, owner);
    }
    db.module_assignments()
        .is_none_or(|modules| modules.module_of(db, from) == modules.module_of(db, owner))
}

/// Check internal access when the requester is a classpath view without a file.
pub fn can_read_internal_from(
    db: &dyn Db,
    from: &crate::CompilationId,
    owner: &crate::CompilationId,
) -> bool {
    let Some(table) = db.file_compilations() else {
        return from == owner;
    };
    let graph = table.compilations(db);
    // A friend grants its refined declarations, but not its own friends.
    let mut pending = vec![(from, true)];
    let mut seen = FxHashSet::default();
    while let Some((id, follow_friends)) = pending.pop() {
        if id == owner {
            return true;
        }
        if seen.insert((id, follow_friends))
            && let Some(c) = graph.get(id)
        {
            if follow_friends {
                pending.extend(c.friend_compilations.iter().map(|friend| (friend, false)));
            }
            pending.extend(
                c.kmp_depends_on
                    .iter()
                    .map(|parent| (parent, follow_friends)),
            );
        }
    }
    false
}
