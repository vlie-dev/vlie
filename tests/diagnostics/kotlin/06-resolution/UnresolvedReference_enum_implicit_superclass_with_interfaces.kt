//! verdict: kotlinc 2.4.20 accept h=a5c2487616249803
//! tests: K06004 enum-implicit-superclass-with-interfaces
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

interface Tagged {
    val tag: String
}

enum class JavaVersion : Comparable<JavaVersion> {
    A, B;
    val displayName: String = name
    fun later(last: JavaVersion): Boolean = last.ordinal > this.ordinal
    fun ordered(other: JavaVersion): Int = compareTo(other)
}

enum class TaggedVersion : Tagged {
    X, Y;
    override val tag: String = name
    fun index(): Int = ordinal
}

enum class PlainVersion {
    FIRST, SECOND;
    val displayName: String = name
    fun later(last: PlainVersion): Boolean = last.ordinal > this.ordinal
}

fun readExternally(a: JavaVersion, b: JavaVersion, t: TaggedVersion, p: PlainVersion): Int {
    val names: String = a.name + t.name + t.tag + p.name
    return names.length + a.ordinal + a.compareTo(b) + t.ordinal + p.ordinal
}
