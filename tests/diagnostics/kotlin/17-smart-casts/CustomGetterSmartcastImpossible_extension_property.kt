// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
val String.suffix: String? get() = null

fun length(name: String): Int {
    if (name.suffix != null) return name.suffix.length
                                 // ^^^^^^^^^^^ K17002 extension-property
    return 0
}
