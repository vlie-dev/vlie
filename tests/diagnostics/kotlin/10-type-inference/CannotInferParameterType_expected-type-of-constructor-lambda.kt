//! tests: K10006 expected-type-of-constructor-lambda
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=875743540591116c RETURN_VALUE_NOT_USED_COERCION@12:38 RETURN_VALUE_NOT_USED@18:5 RETURN_VALUE_NOT_USED@26:5
// A constructor's parameters give the lambdas passed to it their types.
class Req {
    val session: Map<String, String> = mapOf()
    fun go() {}
}
open class Request(val s: String, handler: Req.() -> Unit)
open class Plain(handler: (String) -> Unit)
val inside = Request("", { go() })
val trailing = Request("") { session.get("x") }
class Derived : Request("", { go() })
class Secondary : Plain {
    constructor() : super({ it.length })
}
fun bodies() {
    object : Request("", { go() }) {}
    class Local : Plain({ it.length })
}
fun <T> failure(): T = throw IllegalStateException()
fun thrown(): Nothing = throw failure()
abstract class Listener
interface Node { fun visit() }
fun ownParameters(n: String) {
    object : Listener() {
        fun on(n: Node) = n.visit()
    }
}
class Closure {
    val text = "K"
    val closure = { text }
    val value: String = closure()
}
