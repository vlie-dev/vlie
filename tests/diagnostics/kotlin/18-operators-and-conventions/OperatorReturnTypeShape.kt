//! tests: K18001 nullable-and-generic-returns
//! tests: K18003 nullable-and-generic-returns
typealias MaybeUnit = Unit?
typealias MaybeInt = Int?
@Target(AnnotationTarget.TYPE) annotation class Mark

class C {
    operator fun plusAssign(n: Int): Unit? = null //~ K18001
    operator fun minusAssign(n: List<Unit>): List<Unit> = n //~ K18001
    operator fun timesAssign(n: Int): MaybeUnit = null //~ K18001
    operator fun divAssign(n: Int): (Unit?) = null //~ K18001
    operator fun remAssign(n: Int): (Unit) {}
    operator fun remAssign(n: Boolean): (@Mark Unit)? = null //~ K18001
    operator fun compareTo(n: Int): Int? = null //~ K18003
    operator fun compareTo(n: List<Int>): List<Int> = n //~ K18003
    operator fun compareTo(n: String): MaybeInt = null //~ K18003
    operator fun compareTo(n: Boolean): (Int) = 0
}
