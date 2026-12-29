//! tests: K16014 extension-receivers
//! tests: K16014 matching-extension
//! tests: K16015 extension-result
//! tests: K16006 extension-operator
//! tests: K16006 unknown-provided-type
//! tests: K16016 extension-operator
// An extension operator answers for a delegate only when its receiver takes the
// delegate's type, wherever it stands in the file.
import kotlin.reflect.KProperty
class A
class B
class C
class G<T>
open class P
class Q : P()
interface I
class J : I
operator fun B.getValue(t: Any?, p: KProperty<*>): Int = 1
operator fun A.getValue(t: Any?, p: KProperty<*>): String = ""
operator fun <T> G<T>.getValue(t: Any?, p: KProperty<*>): Int = 1
operator fun P.getValue(t: Any?, p: KProperty<*>): Int = 1
operator fun I.getValue(t: Any?, p: KProperty<*>): Long = 1L
operator fun <T> List<T>.getValue(t: Any?, p: KProperty<*>): T = this[0]
fun <T : A> locals(t: T) {
    val a: String by A()
    val b: Int by B()
    val c: Int by G<String>()
    val d: Int by Q()
    val e: String by t
    val f: Long by J()
    val g: Int by listOf(1)
    val h: Int by C()
               // ^^^ K16014
    val i: Int by A()
               // ^^^ K16015
}
class Members {
    val a: String by A()
    val b: Int by B()
    val c: Int by Q()
}
// A provider whose result type is unknown reports nothing.
class Value<T> {
    operator fun getValue(t: Any?, p: KProperty<*>): T = throw Exception()
}
class Buildee<T> {
    fun yield(t: T) {}
}
class Provider<T>(val b: Buildee<T>) {
    operator fun provideDelegate(t: Any?, p: KProperty<*>): Value<T> = Value()
}
fun <T> build(f: Buildee<T>.() -> Unit): Buildee<T> = Buildee<T>().apply(f)
fun provided() {
    build {
        val a: String by Provider(this)
        yield("")
    }
}
