//! tests: K06004 for-iterator-report-site
//! verdict: kotlinc 2.5.0 reject h=eb8cd73d3a2fda09 ITERATOR_MISSING@6:15
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun f(x: Int) {
    for (i in x) {}
//            ^ K06004
}
