//! tests: K12004 nullable-type-parameter-unsafe-member
//! verdict: kotlinc 2.4.20 reject h=2ed9d2a9791982af UNSAFE_CALL@6:54
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun <T : CharSequence> length(value: T?): Int = value.length //~ K12004
