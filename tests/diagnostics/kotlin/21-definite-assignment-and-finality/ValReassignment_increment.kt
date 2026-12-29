// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun increment(p: Int) {
    val x = 1
    x++ //~ K21002 increment
    --p //~ K21002 increment
}
