//! tests: K11003 outer-property-behind-nearer-method-and-local-function
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=9983d41aa7202622
//! language-version: 2.0
class Reader {
    fun items() {}
}

class Writer {
    fun label() {}
}

val items: String = "ok"
var label: String = "before"

fun Reader.readTopLevel(): String {
    items()
    return items
}

fun Writer.writeTopLevel() {
    label()
    label = "after"
}

fun readThroughLocalFunction(): String {
    fun items(): Int = 42
    val n: Int = items()
    return items
}
