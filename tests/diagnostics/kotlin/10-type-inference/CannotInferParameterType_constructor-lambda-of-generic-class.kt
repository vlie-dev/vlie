//! tests: K10006 constructor-lambda-of-generic-class
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=86f74b53b8507678 RETURN_VALUE_NOT_USED_COERCION@17:45 RETURN_VALUE_NOT_USED@25:5
package constructor.lambda

class Holder<T : Any>(val block: (Holder<T>.() -> Unit)? = null) {
    var handler: ((T) -> Unit)? = null
    fun on(h: (T) -> Unit) {}
}

fun handleInt(arg: Int) = Unit

fun box() {
    val a = Holder { handler = { handleInt(it) } }
    val b = Holder { on { handleInt(it) } }
    val c = Holder<Int> { handler = { handleInt(it) } }
    val d = Holder<String> { handler = { it.length } }
}

class Named<T>(val first: T, val build: Named<T>.(T) -> Unit)

fun named() {
    Named("a") { println(first); println(it) }
    Named<String>("a") { println(it.length + first.length) }
    object : Task<Int>({ it.plus(1) }) {}
}

open class Task<T>(val run: (T) -> T)
