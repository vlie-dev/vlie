//! verdict: kotlinc 2.4.20 reject h=04d856ea8e278615 UNRESOLVED_REFERENCE@6:5 RETURN_NOT_ALLOWED@6:15
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun f() {
    unknown { return } //~ K06004
//~^ K19009 unresolved-callee
}
