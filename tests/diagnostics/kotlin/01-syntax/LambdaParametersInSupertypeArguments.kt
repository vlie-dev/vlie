//! expect: none
//! verdict: kotlinc 2.4.20 accept h=2573e4258f165795
// `Base(x: T)` is a function type with a named parameter. A name and a colon
// further inside the arguments are those of a lambda or a declaration.
open class Base(val value: Any)

class WithLambda : Base({ x: Int -> x })
class WithTwoParameters : Base({ x: Int, y: Int -> x + y })
class WithFunction : Base(fun(x: Int): Int = x)
class WithObject : Base(object { val x: Int = 1 })
class WithSubject : Base(when (val x: Int = 1) { else -> x })
class Nested : Base(object { inner class Inner : Base({ x: Int -> x }) })
val literal = object : Base(run { val x: Int = 1; x }) {}

fun context(first: (Int) -> Int, second: () -> Unit): Int = first(1).also { second() }
val callNamedContext = context({ x: Int -> x }) { }

typealias Named = (Int, name: String) -> Unit
val nestedName: (outer: (inner: Int) -> Unit) -> Unit = { }
val parenthesized: ((name: Int) -> Unit)? = { }
val softKeywords: (data: Int, value: (Int) -> Int) -> Unit = { _, _ -> }
