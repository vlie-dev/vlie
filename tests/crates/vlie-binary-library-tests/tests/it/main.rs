// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public binary declarations, class-file decoding, Kotlin metadata,
//! archive, and library index tests.

use vlie_test_support as _;

mod cache_home {
    use std::env;
    use std::ffi::c_int;
    use std::fs;
    use std::io;
    use std::path::{Path, PathBuf};
    use std::sync::OnceLock;

    const CACHE_HOME_ENV: &str = "XDG_CACHE_HOME";
    const TEST_CACHE_HOME_ENV: &str = "VLIE_TEST_BINARY_LIBRARY_CACHE_HOME";

    static CACHE_HOME: OnceLock<PathBuf> = OnceLock::new();

    // SAFETY: these sections hold function pointers invoked once before `main`
    // using the C calling convention while the process is single-threaded.
    #[used]
    #[cfg_attr(
        target_vendor = "apple",
        unsafe(link_section = "__DATA,__mod_init_func,mod_init_funcs")
    )]
    #[cfg_attr(windows, unsafe(link_section = ".CRT$XCU"))]
    #[cfg_attr(
        not(any(target_vendor = "apple", windows)),
        unsafe(link_section = ".init_array")
    )]
    static BEFORE_MAIN: extern "C" fn() = isolate_cache;

    // SAFETY: C standard library declaration of `atexit`; registering a
    // process-exit callback has no preconditions.
    unsafe extern "C" {
        safe fn atexit(callback: extern "C" fn()) -> c_int;
    }

    extern "C" fn isolate_cache() {
        if env::var_os(TEST_CACHE_HOME_ENV).is_some() {
            return;
        }
        let home = match create() {
            Ok(home) => home,
            Err(error) => panic!("no cache directory for this test process: {error}"),
        };
        // SAFETY: `main` has not started yet, so the process has one thread.
        unsafe {
            env::set_var(CACHE_HOME_ENV, &home);
            env::set_var(TEST_CACHE_HOME_ENV, &home);
        }
        if CACHE_HOME.set(home).is_ok() {
            atexit(remove);
        }
    }

    extern "C" fn remove() {
        if let Some(home) = CACHE_HOME.get() {
            fs::remove_dir_all(home).ok();
        }
    }

    fn create() -> io::Result<PathBuf> {
        let parent = if cfg!(windows) {
            std::path::absolute(env::temp_dir())?
        } else {
            env::temp_dir().canonicalize()?
        };
        let mut number = 0_u32;
        loop {
            let home = parent.join(format!(
                "vlie-test-binlib-cache-{}-{number}",
                std::process::id()
            ));
            match create_private(&home) {
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => number += 1,
                created => return created.map(|()| home),
            }
        }
    }

    #[cfg(unix)]
    fn create_private(path: &Path) -> io::Result<()> {
        use std::os::unix::fs::DirBuilderExt as _;

        fs::DirBuilder::new().mode(0o700).create(path)
    }

    #[cfg(not(unix))]
    fn create_private(path: &Path) -> io::Result<()> {
        fs::create_dir(path)
    }
}

mod class_reader_properties;
mod jar_integration;
mod jimage;
mod kotlin_reader_properties;
mod library_symbols;
mod mutation;

mod automatic_module_names;
mod binary_archives_coverage;
mod binary_class_model;
mod binary_kotlin_model;
mod binary_model_defaults;
mod binary_module_descriptor;
mod class_file_coverage;
mod class_file_reads;
mod class_reference_index;
mod hosted_archive_views;
mod jar_archive_reads;
mod jdk_discovery;
mod jdk_module_queries;
mod jimage_public;
mod klib_archive;
mod kotlin_module_mapping;
mod kotlin_name_keys;
mod kotlin_project_structure;
mod library_class_names;

mod bytecode_nullability_defaults;
mod class_parameter_shapes;
mod class_reference_pool;
mod fragment_name_budget;
mod jar_directory_identity_and_limits;
mod jdk_module_descriptor_cache;
mod jvm_signature_grammar;
mod klib_facade_identity;
mod kotlin_builtins_public;
mod kotlin_metadata_proto_coverage;
mod kotlin_metadata_public;
mod kotlin_metadata_reconcile_coverage;
mod kotlin_relocated_classes;
mod library_cache_writer_contract;
mod library_callable_table_contract;
mod library_decode_accounting;
mod library_directory_indexes;
mod library_directory_queries;
mod library_disk_cache_contract;
mod library_index_cache_coverage;
mod library_index_queries;
mod library_index_symbols_coverage;
mod library_prefetch;
mod library_prefetch_workers;
mod library_query_cache_identity;
mod library_stub_memo_contract;
mod library_symbol_cache_contract;
mod library_symbol_index_contract;
mod macos_jdk_discovery;
mod metadata_proto_limits;
mod metadata_reconcile_fixtures;
mod metadata_reconciliation;
mod metadata_relocation_reconciliation;
mod metadata_wire;
mod opened_archive_manifest;
mod runtime_image_identity;
mod stdlib_archive_names;

/// Renders a [`vlie_binary_declarations::TypeRef`] for concise test assertions.
pub(crate) fn display_name(ty: &vlie_binary_declarations::TypeRef) -> String {
    use vlie_binary_declarations::{TypeArg, TypeRef};

    match ty {
        TypeRef::Single(name) | TypeRef::TypeVariable(name) => name.to_string(),
        TypeRef::Array { inner, dims } => {
            format!("{}{}", display_name(inner), "[]".repeat(*dims as usize))
        }
        TypeRef::Generic { base, args, .. } => {
            if args.is_empty() {
                base.to_string()
            } else {
                let args_str = args
                    .iter()
                    .map(|arg| match arg {
                        TypeArg::Type(t) => display_name(t),
                        TypeArg::Wildcard { bound: Some(t) } => {
                            format!("? extends {}", display_name(t))
                        }
                        TypeArg::SuperWildcard { bound } => {
                            format!("? super {}", display_name(bound))
                        }
                        TypeArg::Wildcard { bound: None } => "?".to_string(),
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("{base}<{args_str}>")
            }
        }
    }
}
