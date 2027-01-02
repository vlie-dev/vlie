// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Imports of a Kotlin file that the parser recovers.

use crate::import_support::{singles, stars};
use vlie_declaration_resolution::file_import_map;
use vlie_salsa::TestDb;

#[test]
fn an_import_without_a_name_binds_nothing() {
    for text in [
        "import\nfun f() = 1",
        "import *\nfun f() = 1",
        "import as X\nfun f() = 1",
    ] {
        let (db, file) = TestDb::single_kotlin(text);
        let map = file_import_map(db.db(), file);
        assert_eq!(singles(db.db(), &map), Vec::<String>::new(), "{text}");
        let written = &map.on_demand[..map.first_implicit];
        assert_eq!(stars(db.db(), written), Vec::<String>::new(), "{text}");
    }
}
