//! enable: K20003
//! tests: K20001 do-while-returns
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun value(c: Boolean): Int {
    do {
        return 1
    } while (c) //~ K20003
}
