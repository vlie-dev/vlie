//! verdict: kotlinc 2.4.20 accept h=db60313602b09c60
//! expect: none
//! tests: K12004 stdlib-contract
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun requireNullCheck(x: String?): Int {
    require(x != null)
    return x.length
}

fun requireWithLazyMessage(x: String?): Int {
    require(x != null) { "missing" }
    return x.length
}

fun checkTypeTest(x: Any?): Int {
    check(x is String)
    return x.length
}

fun checkWithLazyMessage(x: Any?): Int {
    check(x is String) { "expected String" }
    return x.length
}

fun checkNotNullLocal(x: String?): Int {
    checkNotNull(x)
    return x.length
}

fun checkNotNullWithMessage(x: String?): Int {
    checkNotNull(x) { "missing" }
    return x.length
}

fun requireNotNullLocal(x: String?): Int {
    requireNotNull(x)
    return x.length
}

fun requireNotNullWithMessage(x: String?): Int {
    requireNotNull(x) { "missing" }
    return x.length
}

fun isNullOrEmptyIf(s: String?): Int {
    if (!s.isNullOrEmpty()) {
        return s.length
    }
    return 0
}

fun isNullOrBlankIf(s: String?): Int {
    if (!s.isNullOrBlank()) {
        return s.length
    }
    return 0
}

fun isNullOrEmptyEarlyReturn(s: String?): Int {
    if (s.isNullOrEmpty()) return 0
    return s.length
}

fun isNullOrEmptyLogicalOr(s: String?): Boolean =
    s.isNullOrEmpty() || s.length == 0

fun isNullOrEmptyLogicalAnd(s: String?): Boolean =
    !s.isNullOrEmpty() && s.length > 0

fun isNullOrEmptyInsideRequire(s: String?): Int {
    require(!s.isNullOrEmpty())
    return s.length
}

fun isNullOrEmptyComparison(s: String?): Int {
    if (s.isNullOrEmpty() == false) {
        return s.length
    }
    return 0
}

fun isNullOrEmptyWhen(s: String?): Int = when (s.isNullOrEmpty()) {
    true -> 0
    false -> s.length
}

fun collectionIsNullOrEmpty(xs: List<String>?): Int {
    if (!xs.isNullOrEmpty()) {
        return xs.size
    }
    return 0
}
