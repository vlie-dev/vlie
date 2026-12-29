// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun f(c: Boolean) {
    while (run { if (c) break; c }) {} //~ K19001 loop-condition
}

fun g(c: Boolean) {
    for (x in listOf(run { if (c) break; 1 })) {} //~ K19001 loop-condition
}
