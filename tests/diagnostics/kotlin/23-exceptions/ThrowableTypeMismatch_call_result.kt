// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun message(): String = "boom"

fun f() {
    throw message() //~ K23001 call-result
}
