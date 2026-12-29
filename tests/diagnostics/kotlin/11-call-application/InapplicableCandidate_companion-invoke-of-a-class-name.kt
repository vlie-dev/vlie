//! tests: K11003 companion-invoke-of-a-class-name
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=09995b21312b8ebc
class Plain(val n: Int) {
    companion object {
        operator fun invoke(x: Int) = "s"
        operator fun invoke(x: String) = 1
        operator fun invoke(a: Int, b: Int) = 2L
    }
}
abstract class Abstract { companion object { operator fun invoke(x: Int) = "s" } }
sealed class Sealed { companion object { operator fun invoke(x: Int) = "s" } }
object Single { operator fun invoke(x: Int) = "s" }
class Hidden private constructor(val n: Int) {
    companion object { operator fun invoke(x: Int) = "s" }
}
class Outer {
    object Nested { operator fun invoke(x: Int) = "s" }
    class Inner { companion object { operator fun invoke(x: Int) = "s" } }
    interface Shape { companion object { operator fun invoke(x: Int) = "s" } }
}
class Generic<T>(val t: T) { companion object { operator fun invoke(a: Int, b: Int) = "s" } }
class Extended { companion object }
operator fun Extended.Companion.invoke(x: Int) = "s"

val constructed: Plain = Plain(1)
val byText: Int = Plain("a")
val byTwo: Long = Plain(1, 2)
val ofAbstract: String = Abstract(1)
val ofSealed: String = Sealed(1)
val ofObject: String = Single(1)
val ofHidden: String = Hidden(1)
val ofNestedObject: String = Outer.Nested(1)
val ofNestedClass: String = Outer.Inner(1)
val ofNestedInterface: String = Outer.Shape(1)
val ofGeneric: String = Generic(1, 2)
val genericItself: Generic<Int> = Generic(1)
val ofExtension: String = Extended(1)
