//! verdict: kotlinc 2.4.20 reject h=2a99a51e1f2b9db6 UNSAFE_CALL@15:13 UNSAFE_CALL@20:13 UNSAFE_CALL@25:13 UNSAFE_CALL@30:17
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun require(cond: Boolean) {}

fun checkNotNull(value: Any?) {}

fun requireNotNull(value: Any?) {}

fun String?.isNullOrEmpty(): Boolean = true

fun shadowedRequireDoesNotNarrow(x: String?): Int {
    require(x != null)
    return x.length //~ K12004 shadowed-contract-name
}

fun shadowedCheckNotNullDoesNotNarrow(x: String?): Int {
    checkNotNull(x)
    return x.length //~ K12004 shadowed-contract-name
}

fun shadowedRequireNotNullDoesNotNarrow(x: String?): Int {
    requireNotNull(x)
    return x.length //~ K12004 shadowed-contract-name
}

fun shadowedIsNullOrEmptyDoesNotNarrow(s: String?): Int {
    if (!s.isNullOrEmpty()) {
        return s.length //~ K12004 shadowed-contract-name
    }
    return 0
}
