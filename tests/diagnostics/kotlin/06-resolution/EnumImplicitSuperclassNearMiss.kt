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
