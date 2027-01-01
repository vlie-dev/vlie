//! enable: K20003
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun use(a: Int, b: Int) {}

fun pick(missing: Int) {
    use(return, missing)
             // ^ K20003 rest-of-expression
}
