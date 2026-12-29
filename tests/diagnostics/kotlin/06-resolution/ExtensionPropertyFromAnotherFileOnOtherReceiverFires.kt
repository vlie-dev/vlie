//! verdict: kotlinc 2.4.20 reject h=f689b33a742687cf UNRESOLVED_REFERENCE_WRONG_RECEIVER@46:7 UNRESOLVED_REFERENCE_WRONG_RECEIVER@47:7 UNRESOLVED_REFERENCE_WRONG_RECEIVER@48:7 NONE_APPLICABLE@49:7 NONE_APPLICABLE@50:7 UNRESOLVED_REFERENCE@51:7 UNRESOLVED_REFERENCE@52:7 UNRESOLVED_REFERENCE_WRONG_RECEIVER@53:8 UNRESOLVED_REFERENCE_WRONG_RECEIVER@57:7 FUNCTION_CALL_EXPECTED@61:7 UNRESOLVED_REFERENCE_WRONG_RECEIVER@61:7 UNRESOLVED_REFERENCE_WRONG_RECEIVER@68:11
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: lib/Lib.kt =====
package lib

class Writer
class Sink
val Writer.imported: Int get() = 0
val Writer.starred: Int get() = 0
val Writer.two: Int get() = 0
fun Writer.onlyFunction(): Int = 0
var Writer.settable: Int
    get() = 0
    set(value) {}
class Holder { val Writer.member: Int get() = 0 }

// ===== file: lib2/Lib.kt =====
package lib2

val lib.Sink.two: Int get() = 0

// ===== file: p/Other.kt =====
package p

import lib.Writer

val Writer.samePackage: Int get() = 0
val Writer.both: Int get() = 0

// ===== file: p/Use.kt =====
package p

import lib.imported
import lib.settable
import lib.two
import lib2.two
import lib.*

class Reader

val Sink.both: Int get() = 0

fun read(r: Reader) {
    r.samePackage //~ K06011
    r.imported //~ K06011
    r.starred //~ K06011
    r.two //~ K11003
    r.both //~ K11003
    r.member //~ K06004
    r.lastIndex //~ K06004
    r?.imported //~ K06011
}

fun write(r: Reader) {
    r.settable = 1 //~ K06011
}

fun functionOnly(r: Reader) {
    r.onlyFunction //~ K06011
}

class Outer {
    val Writer.inner: Int get() = 0

    fun member(r: Reader) {
        r.inner //~ K06011
    }
}
