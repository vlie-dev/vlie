// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun f(c: Boolean) {
    while (run { if (c) continue; c }) {} //~ K19002 loop-condition
}
