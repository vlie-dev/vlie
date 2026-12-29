//! verdict: kotlinc 2.4.20 accept h=f11e2603a626aaf0
//! tests: K06009 nested-companion-value
//! expect: none
class Outer {
    class Nested {
        companion object {
            fun answer(): Int = 42
        }
    }
}

fun use(): Int {
    val nested = Outer.Nested
    return nested.answer()
}
