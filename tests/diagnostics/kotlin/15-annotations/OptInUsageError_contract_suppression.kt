//! tests: K15001 contract-suppression
//! verdict: kotlinc 2.5.0 reject h=2a536e67ab45949b OPT_IN_USAGE_ERROR@27:22
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import kotlin.contracts.*

@Suppress("OPT_IN_USAGE_ERROR", "OPT_IN_USAGE_FUTURE_ERROR")
fun runOnce(block: () -> Unit): Boolean {
    contract { callsInPlace(block, InvocationKind.EXACTLY_ONCE) }
    block()
    return true
}

fun test(x: Any) {
    if (x is String && runOnce { x.length }) x.length
    if (x !is String || runOnce { x.length }) return
}

@RequiresOptIn(level = RequiresOptIn.Level.ERROR)
annotation class Marker

@Marker
fun unstable() {}

@Suppress("OPT_IN_USAGE_FUTURE_ERROR")
fun stillReports() { unstable() } //~ K15001 top-level-call
