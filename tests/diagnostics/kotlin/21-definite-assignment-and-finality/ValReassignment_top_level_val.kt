// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
val limit = 10

fun raise() {
    limit = 11 //~ K21002 top-level-val
}
