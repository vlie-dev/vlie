// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
val current: String? get() = null

fun length(): Int {
    if (current != null) return current.length
                             // ^^^^^^^ K17002 top-level-getter
    return 0
}
