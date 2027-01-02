// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::Language;
use vlie_test_mocks::TestDb;

use vlie_ide_edit::transaction::{RefactoringTransaction, TransactionError};

#[test]
fn target_identity_unifies_windows_verbatim_ordinary_and_drive_cases() {
    let mut db = TestDb::new();
    db.add_file_at(
        r"\\?\C:/Users/alice/src/RenameMe.java",
        "class RenameMe {}",
        Language::Java,
    );
    db.add_file_at(
        r"\\?\UNC\server\share/src/App.java",
        "class App {}",
        Language::Java,
    );
    db.seal_workspace();
    for spelling in [
        r"\\?\C:\Users\alice\src\RenameMe.java",
        r"C:\Users\alice\src\RenameMe.java",
        "c:/Users/alice/src/RenameMe.java",
        "C:/users/ALICE/src/renameme.java",
        r"\\server\share\src\App.java",
    ] {
        let mut tx = RefactoringTransaction::new("collision");
        tx.creates.push((spelling.into(), "class A {}".into()));
        assert!(
            matches!(
                tx.validate(db.db()),
                Err(TransactionError::InvalidTarget(_))
            ),
            "{spelling}"
        );
    }
    let mut tx = RefactoringTransaction::new("distinct");
    tx.creates.push(("src/A.java".into(), "class A {}".into()));
    tx.creates.push(("/src/A.java".into(), "class A {}".into()));
    assert!(tx.validate(db.db()).is_ok());
}

#[test]
fn validate_targets_handles_windows_verbatim_moves_and_cross_spelling_collisions() {
    let mut db = TestDb::new();
    let (_, id) = db.add_file_at(
        r"\\?\C:/Users/alice/project/src/main/java/com/acme/RenameMe.java",
        "package com.acme;\npublic class RenameMe {}\n",
        Language::Java,
    );
    db.add_file_at(
        r"\\?\C:/Users/alice/project/src/main/java/com/acme/Existing.java",
        "package com.acme;\npublic class Existing {}\n",
        Language::Java,
    );
    db.seal_workspace();

    // Moving a verbatim-logical-path file to a fresh name succeeds.
    let mut ok_tx = RefactoringTransaction::new("rename");
    ok_tx.move_file(id, "Renamed.java");
    assert!(ok_tx.validate(db.db()).is_ok());

    // A name that differs in case alone is the file's own path.
    let mut recased = RefactoringTransaction::new("recase");
    recased.move_file(id, "RenameME.java");
    assert!(recased.validate(db.db()).is_ok());

    // Creating a file via an ordinary Windows path that aliases a verbatim
    // workspace file is rejected as a collision.
    for colliding in [
        r"C:\Users\alice\project\src\main\java\com\acme\Existing.java",
        "c:/Users/alice/project/src/main/java/com/acme/Existing.java",
        r"\\?\C:\Users\alice\project\src\main\java\com\acme\Existing.java",
    ] {
        let mut tx = RefactoringTransaction::new("create-existing");
        tx.creates
            .push((colliding.into(), "class Existing {}".into()));
        assert!(
            matches!(
                tx.validate(db.db()),
                Err(TransactionError::InvalidTarget(_))
            ),
            "expected collision for {colliding}"
        );
    }

    // Creating an ordinary Windows path and moving a verbatim file to the
    // same destination in one transaction is rejected as a collision.
    let mut both = RefactoringTransaction::new("create-and-move");
    both.creates.push((
        r"c:/Users/alice/project/src/main/java/com/acme/Target.java".into(),
        "package com.acme;\npublic class Target {}\n".into(),
    ));
    both.move_file(id, "Target.java");
    assert!(matches!(
        both.validate(db.db()),
        Err(TransactionError::InvalidTarget(_))
    ));

    // Moving onto an existing file collides regardless of verbatim form.
    let mut move_existing = RefactoringTransaction::new("move-existing");
    move_existing.move_file(id, "Existing.java");
    assert!(matches!(
        move_existing.validate(db.db()),
        Err(TransactionError::InvalidTarget(_))
    ));
}
