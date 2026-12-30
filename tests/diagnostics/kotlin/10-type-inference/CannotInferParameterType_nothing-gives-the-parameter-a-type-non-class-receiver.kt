//! verdict: kotlinc 2.4.20 reject h=a8cc724dc2147052 VALUE_PARAMETER_WITHOUT_EXPLICIT_TYPE@63:21
// A receiver of a function type, of a bounded type parameter or of a
// smart-cast intersection type gives a lambda argument its parameter type,
// through an extension, a member of a bound or an implicit `invoke`. A
// member two bounds inherit is one candidate. A lambda that nothing gives
// a type still reports.
open class Env {
    fun exec(t: java.util.function.Consumer<Any>) {}
    fun visit(f: (Int) -> Unit) {}
}

fun functionReceiver(f: ((Int) -> Unit)?) {
    f?.also { block -> block(1) }
    f?.let { block -> block(1) }
}

fun <T : Env> boundSam(env: T) {
    env.exec { tx -> tx.hashCode() }
}

fun <T : Env> boundFunction(env: T?) {
    env?.visit { n -> n.inc() }
}

fun <T : Env?> nullableBound(env: T) {
    env?.let { e -> e.visit { n -> n.inc() } }
}

interface Invoker {
    operator fun invoke(f: (Int) -> Unit)
}
class Box<T : Invoker>(val inv: T)

fun <T : Invoker> boundInvoke(b: Box<T>, inv: T) {
    b.inv { n -> n.inc() }
    inv.let { it { n -> n.inc() } }
}

class Holder<T>(val x: T)
operator fun <T> T.invoke(f: (T) -> Unit) {}

fun <T> extensionInvoke(h: Holder<T>) {
    h.x { v -> v.hashCode() }
}

interface Base {
    fun <P> feed(make: () -> P, use: (P) -> Unit)
}
interface Left : Base
interface Right : Base

fun <T> diamond(t: T) where T : Left, T : Right {
    t.feed({ 1 }, { p -> p.inc() })
}

fun intersection(x: Any) {
    if (x is Runnable && x is Comparable<*>) {
        x.let { y -> y.run() }
    }
}

fun <T> nearMiss(x: T) {
    val untyped = { other -> other } //~ K10006 nothing-gives-the-parameter-a-type
}
