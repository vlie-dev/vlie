// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun f(c: Boolean): Int = when {
    else if c -> 1 //~ K22007 else-guard-without-subject
    else -> 0
}
