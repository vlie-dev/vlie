// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun f(x: Int) {
    when (val y: Int by lazy { x }) { //~ K22005 delegated-subject
        else -> println(y)
    }
}
