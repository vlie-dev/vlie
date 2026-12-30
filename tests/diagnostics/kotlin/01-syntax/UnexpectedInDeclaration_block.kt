// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
{ val inBlock: Int = 1 } //~ K01020
private { fun local() {} } //~ K01020
{ //~ K01020
    if (true) { }
}

fun independent() { val x: Int = "" } //~ K08001
