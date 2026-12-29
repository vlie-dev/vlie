//! verdict: kotlinc 2.4.20 reject h=f4ac3bc8d9baf9b7 UNRESOLVED_REFERENCE_WRONG_RECEIVER@20:11 UNRESOLVED_REFERENCE_WRONG_RECEIVER@21:11 NONE_APPLICABLE@28:15 UNRESOLVED_REFERENCE_WRONG_RECEIVER@37:11 UNRESOLVED_REFERENCE_WRONG_RECEIVER@45:11 UNRESOLVED_REFERENCE@56:7 FUNCTION_CALL_EXPECTED@64:15
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class Reader
class Writer
class Sink

class Holder {
    val Writer.member: Int get() = 0
    fun Writer.memberFunction(): Int = 0
}

class Other {
    val Sink.member: Int get() = 0
}

fun given(holder: Holder, r: Reader) {
    with(holder) {
        r.member //~ K06011
        r.memberFunction() //~ K06011
    }
}

fun nested(holder: Holder, other: Other, r: Reader) {
    with(holder) {
        with(other) {
            r.member //~ K11003
            Unit
        }
        Unit
    }
}

fun Any.smartCast(r: Reader) {
    if (this is Holder) {
        r.member //~ K06011
    }
}

class Outer {
    val Writer.own: Int get() = 0

    fun Outer.twice(r: Reader) {
        r.own //~ K06011
    }
}

class Host {
    val regular: Int = 0

    fun Host.other(): Int = 0
}

fun Host.memberIsNoExtension(r: Reader) {
    r.regular //~ K06004
}

fun anonymous(r: Reader) {
    object {
        fun Reader.matching() = 0

        fun read() {
            r.matching
        }
    }
}
