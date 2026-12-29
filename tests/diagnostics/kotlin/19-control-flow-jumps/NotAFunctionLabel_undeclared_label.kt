//! tests: K19006 undeclared-label
//! verdict: kotlinc 2.4.20 reject h=b4abb015b80bc7d6 UNRESOLVED_LABEL@7:17
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun f() {
    run { return@missing } //~ K06002 undeclared-label
}
