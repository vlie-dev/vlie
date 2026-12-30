// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class V {
    operator fun contains(o: V): Int = 0 //~ K18002 boolean-result
    operator fun hasNext(): Boolean? = true //~ K18002 boolean-result
}
