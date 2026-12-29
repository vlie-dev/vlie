//! verdict: kotlinc 2.4.20 reject h=e0b3d833d5060e8a REDECLARATION@14:19 REDECLARATION@15:11
// ===== file: Aliases.kt =====
package p

class Outer {
    typealias Ints = List<Int>
}
// ===== file: Use.kt =====
package q

import p.Outer.Ints as I

class Holder {
    val List<Int>.unit: Long get() = 1L //~ K05001 member-renamed-imported-typealias
    val I.unit: Long get() = 2L
       // ^^^^ K05001 member-renamed-imported-typealias
}
