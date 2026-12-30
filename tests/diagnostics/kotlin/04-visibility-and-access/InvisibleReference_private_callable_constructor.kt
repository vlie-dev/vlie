//! verdict: kotlinc 2.4.20 reject h=89ca1e37bad75445 INVISIBLE_REFERENCE@13:32 INVISIBLE_REFERENCE@14:43 INVISIBLE_REFERENCE@15:42 INVISIBLE_REFERENCE@16:15 INVISIBLE_REFERENCE@17:15 INVISIBLE_REFERENCE@18:15 INVISIBLE_REFERENCE@19:15
class Secret private constructor(val x: Int)
class Outer {
    class Nested private constructor(val x: Int)
    inner class Inner private constructor(val x: Int)
}
open class Protected protected constructor()
abstract class HiddenAbstract private constructor()
sealed class Closed protected constructor()
sealed class DefaultClosed

fun references(outer: Outer) {
    val a: (Int) -> Secret = ::Secret //~ K04002 private-callable-constructor
    val b: (Int) -> Outer.Nested = Outer::Nested //~ K04002 private-nested-callable-constructor
    val c: (Int) -> Outer.Inner = outer::Inner //~ K04002 private-inner-callable-constructor
    val d = ::Protected //~ K04002 protected-callable-constructor
    val e = ::HiddenAbstract //~ K04002 private-callable-constructor
    val f = ::Closed //~ K04002 protected-callable-constructor
    val g = ::DefaultClosed //~ K04002 protected-callable-constructor
}
