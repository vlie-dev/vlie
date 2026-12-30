//! verdict: kotlinc 2.5.0 reject h=b7a5ce2037848ed6 SMARTCAST_IMPOSSIBLE@12:13 SMARTCAST_IMPOSSIBLE@21:27 SMARTCAST_IMPOSSIBLE@30:27 SMARTCAST_IMPOSSIBLE@39:27
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// A fact proved while the alias was stable, or through another place of the
// same value, casts the alias. The writes of the closure break that cast by
// their types.

fun guardedBeforeClosure(p: Int?): Int {
    var x = p
    if (p == null) return 0
    val c = { x = null }
    val r = x.inc() //~ K17005 alias-guarded-elsewhere
    c()
    return r
}

fun guardedThroughItsAlias(p: Int?): Int {
    var x = p
    val y = x
    val c = { x = null }
    if (y != null) return x.inc() //~ K17005 alias-guarded-elsewhere
    c()
    return 0
}

fun guardedThroughItsSource(q: () -> Int?): Int {
    var s = q()
    var x = s
    val c = { x = null }
    if (s != null) return x.inc() //~ K17005 alias-guarded-elsewhere
    c()
    return 0
}

fun sourceGuardedThroughAlias(q: () -> Int?): Int {
    var s = q()
    var x = s
    val c = { s = null }
    if (x != null) return s.inc() //~ K17005 alias-guarded-elsewhere
    c()
    return 0
}
