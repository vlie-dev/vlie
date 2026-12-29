//! tests: K06004 nested-class-constructor-calls
//! tests: K06006 nested-class-constructor-calls
//! verdict: kotlinc 2.4.20 reject h=7ad256aaaf6a074f UNRESOLVED_REFERENCE@28:26 UNRESOLVED_REFERENCE@39:13 INNER_CLASS_CONSTRUCTOR_NO_RECEIVER@40:11 UNRESOLVED_REFERENCE@41:11 UNRESOLVED_REFERENCE@42:11
// `Outer.Nested(x)` creates a nested class, and an inner class is created on
// an instance of the outer one.
class Outer {
    class Nested(val n: Int)
    object Single
    inner class Inner(val n: Int)
}
class WithCompanion {
    companion object {
        class Deep(val n: Int)
        fun Nested() = 1
    }
    class Nested(val n: Int)
    val deep: Deep = Deep(1)
    fun make() = Deep(2).n
}
sealed class Location {
    object None : Location()
    companion object {
        fun None(text: String): Location = None
    }
}
val nested: Outer.Nested = Outer.Nested(1)
val beside: WithCompanion.Nested = WithCompanion.Nested(1)
val deep = WithCompanion.Deep(1) //~ K06004
val throughCompanion = WithCompanion.Companion.Deep(1)
val none: Location = Location.None("")
val library = java.util.AbstractMap.SimpleEntry("a", 1)
fun instances(outer: Outer?) {
    outer?.Inner(1)?.n
    Outer().Inner(2).n
    class Local {
        inner class Inner { fun text() = "" }
    }
    Local().Inner().text().length
    Outer().Nested(1) //~ K06006
    Outer.Inner(1) //~ K06004
    Outer.Missing(1) //~ K06004
    Outer.Single() //~ K14035
}
