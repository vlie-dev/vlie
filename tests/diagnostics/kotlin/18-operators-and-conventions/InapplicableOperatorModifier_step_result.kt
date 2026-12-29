// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class V {
    operator fun inc(): Int = 1 //~ K18002 step-result
    operator fun dec(): V? = this //~ K18002 step-result
}
class W
operator fun W.inc() {} //~ K18002 step-result
operator fun CharSequence.dec(): String? = null //~ K18002 step-result
operator fun <T> T.inc(): Int = 1 //~ K18002 step-result
