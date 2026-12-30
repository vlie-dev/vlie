//! tests: K10003 zero-argument-invoked-value
//! verdict: kotlinc 2.4.20 reject h=3d008153f66cb591 INITIALIZER_TYPE_MISMATCH@34:16
// A value whose `invoke` doesn't take the arguments leaves the call to a
// function of the name, which gives the call its type. One that only an
// extension `invoke` calls comes after every function that takes them.
class Box<T>
fun <T> box(): Box<T> = Box()
class One {
    fun one() = 1
}

class Sink<K> {
    operator fun invoke(k: K): Int = 1
}
class Silent {
    operator fun invoke() {}
}
class Closed {
    private operator fun invoke(k: Box<String>): Int = 1
}
class Later
operator fun Later.invoke(k: Any): Int = 1

fun request(k: Box<String>): String = ""
fun noInvoke(request: String, c: Boolean): String = request(if (c) box() else box())
fun otherArity(request: Silent, c: Boolean): String = request(if (c) box() else box())
fun otherType(request: Sink<Box<Int>>, k: Box<String>): String = request(k)
fun hidden(request: Closed, c: Boolean): String = request(if (c) box() else box())
fun extended(request: Later, k: Box<String>): String = request(k)

fun fits(request: Sink<Box<Int>>, k: Box<Int>): Int = request(k)
fun extendedFits(request: Later, k: Box<Int>): Int = request(k)
fun mismatch(request: Silent, k: Box<String>) {
    val n: Int = request(k)
              // ^^^^^^^^^^ K08001 initializer-type
}

// A property of an extension's receiver is called with its type arguments.
open class Base<K> {
    val f: (K) -> List<K> = { listOf(it) }
    val sink: Sink<K> = Sink()
}
fun Base<One>.function(o: One): Int = f(o)[0].one()
fun Base<One>.operator(o: One): Int = sink(o)
