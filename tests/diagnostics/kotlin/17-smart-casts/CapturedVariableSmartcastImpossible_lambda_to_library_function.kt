// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun read(start: String?): Int {
    var value = start
    kotlin.concurrent.thread { value = null }
    if (value != null) return value.length
                           // ^^^^^ K17005 lambda-to-library-function
    return 0
}
