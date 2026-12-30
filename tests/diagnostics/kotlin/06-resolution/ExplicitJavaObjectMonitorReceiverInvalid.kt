//! verdict: kotlinc 2.5.0 reject h=b119e6d3e0220d70 UNRESOLVED_REFERENCE@6:31 UNRESOLVED_REFERENCE@7:33
//! tests: K06004 monitor-absent-on-kotlin-types
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun plain(value: Any) { value.wait() } //~ K06004
fun text(value: String) { value.notifyAll() } //~ K06004
