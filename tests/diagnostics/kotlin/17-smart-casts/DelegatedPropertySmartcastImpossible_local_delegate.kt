// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun length(): Int {
    val current: String? by lazy { null }
    if (current != null) return current.length
                             // ^^^^^^^ K17003 local-delegate
    return 0
}
