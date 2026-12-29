// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
var current: String? = null

fun length(): Int {
    if (current != null) return current.length
                             // ^^^^^^^ K17001 top-level-var
    return 0
}
