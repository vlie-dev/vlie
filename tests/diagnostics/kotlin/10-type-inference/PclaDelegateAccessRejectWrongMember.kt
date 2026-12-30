//! tests: K06004 pcla-delegate-fixed-member
//! verdict: kotlinc 2.5.0 reject h=14aa0dc86a4d700a UNRESOLVED_REFERENCE@16:19 UNRESOLVED_REFERENCE@20:19 UNRESOLVED_REFERENCE@27:19 UNRESOLVED_REFERENCE@36:19 UNRESOLVED_REFERENCE@42:19 UNRESOLVED_REFERENCE@48:19
import kotlin.reflect.KProperty

class Getter<T>(private val value: T) {
    operator fun getValue(ref: Any?, property: KProperty<*>): T = value
}
interface Source<T> {
    fun get(): T
    val held: Getter<T>
    fun getter(): Getter<T>
}
fun <T> build(block: Source<T>.() -> Unit): T = TODO()
fun callAccess(): Int {
    val result = build { val value: Int by getter() }
    return result.length //~ K06004
}
fun propertyAccess(): Int {
    val result = build { val value: Int by held }
    return result.length //~ K06004
}
fun localAccess(): Int {
    val result = build {
        val delegate = Getter(get())
        val value: Int by delegate
    }
    return result.length //~ K06004
}

class Setter<T>(initial: T) {
    operator fun getValue(ref: Any?, property: KProperty<*>): Int = 0
    operator fun setValue(ref: Any?, property: KProperty<*>, value: T) {}
}
fun setterBound(): Int {
    val result = build { var value: Int by Setter(get()); value = 1 }
    return result.length //~ K06004
}
class Supply<T>(initial: T)
operator fun Supply<Int>.provideDelegate(ref: Any?, property: KProperty<*>): Getter<Int> = Getter(0)
fun provideBound(): Int {
    val result = build { val value by Supply(get()) }
    return result.length //~ K06004
}
class Reader<T>(initial: T)
operator fun Reader<Int>.getValue(ref: Any?, property: KProperty<*>): Int = 0
fun extensionBound(): Int {
    val result = build { val value by Reader(get()) }
    return result.length //~ K06004
}
