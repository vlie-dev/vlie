//! tests: K10003 delegate-local-factory-expected-type
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=d64e275fb6c8c7f7
import kotlin.reflect.KProperty

class Value<T> {
    operator fun getValue(ref: Any?, property: KProperty<*>): T = TODO()
}
class Factory {
    fun <T> make(action: (T) -> Unit): Value<T> = TODO()
}
fun localFactory(factory: Factory): Int {
    val text: String by factory.make { println(it.length) }
    return text.length
}
