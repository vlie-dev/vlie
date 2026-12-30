//! tests: K10003 pcla-delegate-conventions
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=2bb5136973b9bdf3
import kotlin.reflect.KProperty

interface Source<T> { fun get(): T }
fun <T> getterBuild(block: Source<T>.() -> Unit): T = TODO()
class Getter<T>(private val value: T) {
    operator fun getValue(ref: Any?, property: KProperty<*>): T = value
}
fun returnBound(): Int {
    val result = getterBuild { val value: String by Getter(get()) }
    return result.length
}
class Setter<T>(initial: T) {
    operator fun getValue(ref: Any?, property: KProperty<*>): String = ""
    operator fun setValue(ref: Any?, property: KProperty<*>, value: T) {}
}
fun setterBound(): Int {
    val result = getterBuild { var value: String by Setter(get()); value = "text" }
    return result.length
}

class Supply<T>(initial: T)
class TextDelegate {
    operator fun getValue(ref: Any?, property: KProperty<*>): String = "text"
}
operator fun Supply<String>.provideDelegate(ref: Any?, property: KProperty<*>): TextDelegate = TextDelegate()
fun provideBound(): Int {
    val result = getterBuild { val value by Supply(get()) }
    return result.length
}

class Reader<T>(initial: T)
operator fun Reader<String>.getValue(ref: Any?, property: KProperty<*>): String = "text"
fun extensionBound(): Int {
    val result = getterBuild { val value by Reader(get()) }
    return result.length
}
