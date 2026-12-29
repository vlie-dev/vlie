//! expect: none
//! tests: K20001 nothing-call
//! tests: K20001 in-place-lambda-returns
//! tests: K20001 stdlib-nothing-call
// A call of type `Nothing` (`TODO()`, `error(..)` or a function declared to
// return `Nothing`) ends its path as a `throw` does: a body ending in one has
// no fall-through to report, a `Nothing` value meets any declared type, and
// what follows a guard ending in one sees the guard's smart cast. A lambda a
// call runs in place, `with` or `let`, that cannot complete ends the path too.
fun fail(): Nothing = throw IllegalStateException()

fun todo(): Int { TODO() }
fun failed(): String { error("unreachable") }
fun declared(): Int { fail() }
fun typed() { val unknown: Int = TODO() }
fun elvis(x: Int?): Int { val y = x ?: TODO(); return y }
fun branches(c: Boolean): Int { if (c) return 1 else TODO() }
fun guarded(s: String?): Int { if (s == null) error("no"); return s.length }

class Box(val n: Int)
fun inPlaceReturn(b: Box): Int { b.let { return it.n } }
fun inPlaceBranches(b: Box, c: Boolean): Int { b.let { if (c) return 1 else return 2 } }

class Holder(val bytes: ByteArray)
class Outer {
    class Nested {
        fun find(s: String): Holder? { TODO() }
        fun pick(b: Box): Int { b.let { return it.n } }
    }
}
