// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Full Change Signature refactoring across override families and call sites
//! for Java and Kotlin.

#[cfg(test)]
use vlie_test_support as _;

#[path = "signature/mod.rs"]
pub mod refactor_signature;

use vlie_ide_core::{
    access, cursor_scope, expression_types, file_references, implementation, may_spell, references,
    symbol,
};
use vlie_ide_edit::{formatting, member_stub, transaction};

/// Internal fixes bridge exposing `fix_api` plus test-only `compute_fix`,
/// `compute_fix_with_options`, and `FixRegistry` over `ChangeSignature`.
pub(crate) mod fixes {
    pub use vlie_ide_edit::fix_api::*;

    #[cfg(test)]
    static PROVIDERS: &[&dyn FixProvider] = &[&crate::refactor_signature::ChangeSignature];

    #[cfg(test)]
    pub(crate) fn compute_fix(
        db: &vlie_salsa::VlieDatabase,
        file: vlie_salsa::SourceFile,
        data: &FixData,
        options: &crate::formatting::FormatOptions,
    ) -> Result<crate::transaction::RefactoringTransaction, crate::transaction::TransactionError>
    {
        compute_refactoring_with_options(PROVIDERS, db, file, data, options, &[])
    }

    #[cfg(test)]
    pub(crate) fn compute_fix_with_options(
        db: &vlie_salsa::VlieDatabase,
        file: vlie_salsa::SourceFile,
        data: &FixData,
        options: &crate::formatting::FormatOptions,
        refactor_options: &[(String, String)],
    ) -> Result<crate::transaction::RefactoringTransaction, crate::transaction::TransactionError>
    {
        compute_refactoring_with_options(PROVIDERS, db, file, data, options, refactor_options)
    }

    #[cfg(test)]
    #[derive(Copy, Clone)]
    pub(crate) struct FixRegistry(&'static [&'static dyn FixProvider]);

    #[cfg(test)]
    impl Default for FixRegistry {
        fn default() -> Self {
            Self(PROVIDERS)
        }
    }

    #[cfg(test)]
    impl FixRegistry {
        pub(crate) fn options(
            self,
            db: &vlie_salsa::VlieDatabase,
            file: vlie_salsa::SourceFile,
            data: &FixData,
        ) -> Vec<RefactoringOption> {
            let level = LanguageLevel::of_file(db, file);
            self.0
                .iter()
                .copied()
                .filter(|p| supports(*p, file.language(db), level))
                .find_map(|p| {
                    let opts = p.options(db, file, data);
                    (!opts.is_empty()).then_some(opts)
                })
                .unwrap_or_default()
        }

        pub(crate) fn cli_option_keys(
            self,
            db: &vlie_salsa::VlieDatabase,
            file: vlie_salsa::SourceFile,
            data: &FixData,
        ) -> Vec<smol_str::SmolStr> {
            let level = LanguageLevel::of_file(db, file);
            self.0
                .iter()
                .copied()
                .filter(|p| supports(*p, file.language(db), level))
                .find_map(|p| {
                    let keys = p.cli_option_keys(db, file, data);
                    (!keys.is_empty()).then_some(keys)
                })
                .unwrap_or_default()
        }

        pub(crate) fn requires_input_prompt(
            self,
            db: &vlie_salsa::VlieDatabase,
            file: vlie_salsa::SourceFile,
            data: &FixData,
        ) -> bool {
            let level = LanguageLevel::of_file(db, file);
            self.0
                .iter()
                .copied()
                .filter(|p| supports(*p, file.language(db), level))
                .any(|p| p.requires_input_prompt(data))
        }
    }
}
use vlie_ide_rename::rename;
use vlie_ide_view::signature;

/// Internal navigation bridge.
pub(crate) mod navigation {
    pub use vlie_ide_core::navigation::*;
}

/// Internal moniker bridge.
pub(crate) mod moniker {
    pub use vlie_ide_core::moniker::*;
}

/// Internal hierarchy bridge.
pub(crate) mod hierarchy {
    pub use vlie_ide_core::hierarchy::*;
}

/// Internal refactor bridge for paths inside `refactor_signature`.
pub(crate) mod refactor {
    pub use vlie_ide_change_sig::change_signature;
    pub use vlie_ide_change_sig::helpers as extract;
    pub use vlie_ide_edit::types;
}

#[cfg(test)]
#[path = "../../../../tests/crates/vlie-service-tests/tests/it/library_jar.rs"]
mod library_jar;
#[cfg(test)]
#[path = "../../vlie-service/src/test_jar.rs"]
mod test_jar;
