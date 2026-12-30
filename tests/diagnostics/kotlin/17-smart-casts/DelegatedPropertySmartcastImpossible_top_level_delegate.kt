// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
val current: String? by lazy { null }

fun length(): Int {
    if (current != null) return current.length
                             // ^^^^^^^ K17003 top-level-delegate
    return 0
}
