// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun sign(x: Int): Int {
    when {
        x > 0 -> return 1
        x < 0 -> return -1
    }
} //~ K20001 when-not-exhaustive
