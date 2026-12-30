//! tests: K11002 constructor-argument-mapping
//! verdict: kotlinc 2.4.20 accept h=de00b7fafc3baf43
//! expect: none
package p

class Box(val number: Int) {
    constructor(text: String) : this(text.length)
}
class Task(vararg val names: String, val retries: Int = 0, val finish: () -> Unit)

fun create() {
    val primary: Box = Box(1)
    val secondary: Box = Box("text")
    val task: Task = Task("first", "second") {}
}
