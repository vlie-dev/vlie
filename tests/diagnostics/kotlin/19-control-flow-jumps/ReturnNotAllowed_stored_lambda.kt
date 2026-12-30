//! varies: an unlabeled return
//! verdict: kotlinc 2.4.20 reject h=0705a51cc054f77b RETURN_NOT_ALLOWED@7:15
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun f() {
    val g = { return } //~ K19009 stored-lambda
}
