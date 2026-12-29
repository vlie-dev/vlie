//! verdict: kotlinc 2.4.20 reject h=78c5d173d426db54 UNRESOLVED_REFERENCE@10:20 UNRESOLVED_REFERENCE@12:49 UNRESOLVED_REFERENCE@19:20
//! tests: K06004 enum-implicit-superclass-near-miss
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

enum class JavaVersion : Comparable<JavaVersion> {
    A, B;
    val displayName: String = name
    fun later(last: JavaVersion): Boolean = last.ordinal > this.ordinal
    val bad: Int = missingMember
                // ^^^^^^^^^^^^^ K06004
    fun badOther(last: JavaVersion): Int = last.noSuchProp
                                        // ^^^^^^^^^^^^^^^ K06004
}

enum class PlainVersion {
    FIRST, SECOND;
    val displayName: String = name
    val bad: Int = unknownEnumProp
                // ^^^^^^^^^^^^^^^ K06004
}
