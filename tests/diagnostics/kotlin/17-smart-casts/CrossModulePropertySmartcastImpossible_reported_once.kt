// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun read(pair: Pair<String?, Int>): Int {
    if (pair.first != null) {
        val length: Int = pair.first.length
                       // ^^^^^^^^^^ K17007 reported-once
        val wrong: String = length //~ K08001
        return length
    }
    return 0
}
