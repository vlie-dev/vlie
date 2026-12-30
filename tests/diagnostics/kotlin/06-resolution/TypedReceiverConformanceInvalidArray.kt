//! verdict: kotlinc 2.5.0 reject h=704226c024302688 UNRESOLVED_REFERENCE@7:51 INITIALIZER_TYPE_MISMATCH@8:62
//! tests: K06004 missing-flexible-array-member
//! tests: K08001 annotation-array-element-mismatch
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun missing(): String? = java.io.File(".").list().missing() //~ K06004
annotation class Dir(val locations: Array<java.time.Month> = [java.time.DayOfWeek.MONDAY]) //~ K08001
