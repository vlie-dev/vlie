//! tests: K46001 indexed-write
//! verdict: kotlinc 2.4.20 accept h=80544dd6825249db
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun platformListWrites() {
    val list = java.util.Arrays.asList(1, 2)
    list[0] = 1 //~ K46001 indexed-write
    list[0] += 1 //~ K46001 indexed-write
    list[0]++ //~ K46001 indexed-write
}
