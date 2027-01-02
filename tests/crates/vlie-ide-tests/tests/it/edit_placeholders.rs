// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_mocks::TestDb;

use rowan::TextRange;
use vlie_ide_edit::transaction::{RefactoringTransaction, TransactionError};

/// A mark: its option, the edit it is in, and its span of the new text.
type Mark = (&'static str, usize, u32, u32);

/// Two edits of `ab`, writing `xx-xx` and `y` in place of its letters,
/// validated with `marks`.
fn validated(marks: &[Mark]) -> Result<(), TransactionError> {
    let (db, file) = TestDb::single_java("class A {} // ab\n");
    let id = file.file_id(db.db());
    let edits = [
        TextRange::new(14.into(), 15.into()),
        TextRange::new(15.into(), 16.into()),
    ];
    let mut transaction = RefactoringTransaction::new("mark");
    transaction.edit(db.db(), id, edits[0], "xx-xx")?;
    transaction.edit(db.db(), id, edits[1], "y")?;
    for &(option, edit, start, end) in marks {
        let span = TextRange::new(start.into(), end.into());
        transaction.placeholder(option, id, edits[edit], span);
    }
    transaction.validate(db.db()).map(|_| ())
}

#[test]
fn separate_marks_and_equal_values_of_one_option_are_accepted() {
    for marks in [
        &[("a", 0, 0, 2), ("a", 0, 3, 5)][..],
        &[("a", 0, 0, 2), ("b", 0, 2, 3), ("c", 0, 3, 3)],
        &[("a", 0, 0, 1), ("b", 1, 0, 1)],
    ] {
        assert!(validated(marks).is_ok(), "{marks:?}");
    }
}

#[test]
fn marks_that_overlap_differ_or_leave_the_text_are_refused() {
    for marks in [
        &[("a", 0, 0, 2), ("b", 0, 1, 3)][..],
        &[("a", 0, 0, 2), ("a", 0, 0, 2)],
        &[("a", 0, 1, 1), ("b", 0, 1, 1)],
        &[("a", 0, 0, 4), ("b", 0, 1, 2)],
        &[("a", 0, 0, 2), ("a", 0, 2, 4)],
        &[("a", 0, 0, 2), ("a", 1, 0, 1)],
        &[("a", 0, 0, 9)],
    ] {
        assert!(
            matches!(validated(marks), Err(TransactionError::InvalidTarget(_))),
            "{marks:?}"
        );
    }
}
