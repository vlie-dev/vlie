// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class V {
    operator fun iterator(a: Int): V = this //~ K18002 no-parameter-conventions
    operator fun next(a: Int): V = this //~ K18002 no-parameter-conventions
    operator fun hasNext(a: Int): Boolean = true //~ K18002 no-parameter-conventions
    operator fun component1(a: Int) = 1 //~ K18002 no-parameter-conventions
}
