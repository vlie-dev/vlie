//! tests: K04002 extension-beside-private-property
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=338bac8a24da6675
// A call takes the extension in scope before a property of a function type
// that it can't access, on a written receiver and on an implicit one.
open class Base {
    private val hidden: () -> Int = { 1 }
}

fun Base.hidden(): String = "extension"

class Sub : Base() {
    val inherited: String = hidden()
}

fun written(base: Base): String = base.hidden()

fun scoped(base: Base): String = with(base) { hidden() }
