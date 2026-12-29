// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun f(x: Int) {
    when (var y = x) { //~ K22005 var-subject
        else -> println(y)
    }
}
