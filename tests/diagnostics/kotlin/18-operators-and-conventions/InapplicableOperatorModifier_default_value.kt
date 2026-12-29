// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class X {
    operator fun plus(a: Int = 0): X = this //~ K18002 default-value
    operator fun contains(a: Int = 0): Boolean = true //~ K18002 default-value
}
