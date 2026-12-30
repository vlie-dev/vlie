// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun f() {
    when (val y: Int) { //~ K22005 no-initializer
        else -> println()
    }
}
