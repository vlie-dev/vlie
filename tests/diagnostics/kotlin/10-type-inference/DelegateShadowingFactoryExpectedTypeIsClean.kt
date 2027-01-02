//! tests: K10003 delegate-local-factory-expected-type
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=a8e242361c926033
import kotlin.reflect.KProperty

class Value<T> {
    operator fun getValue(ref: Any?, property: KProperty<*>): T = TODO()
}
class Builder {
    fun <T> make(action: (T) -> Unit): Value<T> = TODO()
}
object MemberFactory
class Owner(val MemberFactory: Builder) {
    fun memberFactory(): Int {
        val text: String by MemberFactory.make { println(it.length) }
        return text.length
    }
}
val String: Builder = Builder()
fun topFactory(): Int {
    val text: String by String.make { println(it.length) }
    return text.length
}
