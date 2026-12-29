// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class W {
    operator fun plus(vararg xs: Int): W = this //~ K18002 vararg
    operator fun rangeUntil(vararg xs: Int): W = this //~ K18002 vararg
}
