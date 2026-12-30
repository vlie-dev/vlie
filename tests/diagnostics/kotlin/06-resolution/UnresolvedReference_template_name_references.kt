//! tests: K06004 template-name-references
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=a8f26a3578337701
val numbers = listOf(1).map { "$it" }
fun mapped() = listOf(1).map { "$it" }
fun nested() = listOf(1).map { "x $it y ${it + 1}" }
context(name: String) fun greeting() = "$name"
class Holder { val texts = listOf(1).map { "x $it y ${it}" } }
