//! tests: K18002 nullable-and-generic-returns
//! varies: nullable, generic, aliased, parenthesized and annotated return types
typealias MaybeUnit = Unit?
typealias MaybeInt = Int?
@Target(AnnotationTarget.TYPE) annotation class Mark

class C {
    operator fun plusAssign(n: Int): Unit? = null //~ K18002
    operator fun minusAssign(n: List<Unit>): List<Unit> = n //~ K18002
    operator fun timesAssign(n: Int): MaybeUnit = null //~ K18002
    operator fun divAssign(n: Int): (Unit?) = null //~ K18002
    operator fun remAssign(n: Int): (Unit) {}
    operator fun remAssign(n: Boolean): (@Mark Unit)? = null //~ K18002
    operator fun compareTo(n: Int): Int? = null //~ K18002
    operator fun compareTo(n: List<Int>): List<Int> = n //~ K18002
    operator fun compareTo(n: String): MaybeInt = null //~ K18002
    operator fun compareTo(n: Boolean): (Int) = 0
}
