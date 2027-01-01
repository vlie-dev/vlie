// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlied_engine::scope::{CheckScopeReport, read_source};

#[test]
fn source_is_read_without_its_byte_order_mark() {
    let read = read_source(&b"\xEF\xBB\xBFclass A {}"[..]).expect("UTF-8");
    assert_eq!(&*read, "class A {}");
}

#[test]
fn source_that_is_not_utf8_is_refused() {
    let error = read_source(&b"class \xFF"[..]).expect_err("not UTF-8");
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
}

#[test]
fn scope_report_formats_singular_and_plural() {
    assert_eq!(
        CheckScopeReport::Changed {
            changed_files: 12,
            dependents: 40,
        }
        .to_string(),
        "vlie: checked 12 changed files and 40 dependents; pass --all for the whole workspace"
    );
    assert_eq!(
        CheckScopeReport::Changed {
            changed_files: 1,
            dependents: 1,
        }
        .to_string(),
        "vlie: checked 1 changed file and 1 dependent; pass --all for the whole workspace"
    );
    assert_eq!(
        CheckScopeReport::Changed {
            changed_files: 1,
            dependents: 0,
        }
        .to_string(),
        "vlie: checked 1 changed file and 0 dependents; pass --all for the whole workspace"
    );
}
