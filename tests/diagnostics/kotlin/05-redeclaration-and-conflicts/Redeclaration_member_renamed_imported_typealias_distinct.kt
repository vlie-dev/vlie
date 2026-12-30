//! expect: none
//! tests: K05001 member-renamed-imported-typealias-distinct
//! verdict: kotlinc 2.4.20 accept h=102316ece272ca92
// ===== file: Aliases.kt =====
package p

class Outer {
    typealias Ints = List<Int>
    typealias Strs = List<String>
}
// ===== file: Use.kt =====
package q

import p.Outer.Ints as I
import p.Outer.Strs as S

class Holder {
    @get:JvmName("a")
    val I.unit: Long get() = 1L

    @get:JvmName("b")
    val S.unit: Long get() = 2L
}
