//! expect: none
//! tests: K23001 assigned-value
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun f() {
    var failure: Throwable? = null
    failure = RuntimeException()
    throw failure
}
