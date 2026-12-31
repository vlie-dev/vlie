//! tests: K09016 type-parameter-named-as-class
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=bbe35ad200aefefe
// ===== file: lib.kt =====
package p

class Helper {
    class Inner
}

object Single {
    fun make(): Int = 1
}
// ===== file: main.kt =====
package q

import p.Helper
import p.Single

class User<Helper, Single> {
    val nested: Helper.Inner = Helper.Inner()
    val single: Int = Single.make()
    val created: p.Helper = Helper()
    val reference: () -> p.Helper = ::Helper
    val classReference: Any = Helper::class
    val instance: Any = Single
}

class Outer {
    class Member {
        class Part
    }

    inner class In<Member> {
        val part: Member.Part = Member.Part()
        val created: Outer.Member = Member()
    }
}

fun <Helper> function(): Int {
    val nested: Helper.Inner = Helper.Inner()
    val classReference: Any = Helper::class
    return nested.hashCode() + classReference.hashCode()
}
