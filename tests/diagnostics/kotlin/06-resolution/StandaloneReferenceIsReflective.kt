// A callable reference that no function type is expected of has its
// reflective class: a mutable property's is a `KMutableProperty`.
import kotlin.reflect.KMutableProperty0
import kotlin.reflect.KProperty0
import kotlin.reflect.KProperty1

class Setting(val fixed: Int, var level: Int)

fun KProperty0<Int>.read(): Int = get()

fun KMutableProperty0<Int>.reset() = set(0)

fun <T> KProperty1<T, Int>.of(value: T): Int = get(value)

fun double(value: Int): Int = value * 2

fun bound(setting: Setting) {
    setting::level.reset()
    val level = setting::level
    level.reset()
    level.set(level.get() + level())
    println(level.read() + setting::fixed.read())
    setting::fixed.reset()
 // ^^^^^^^^^^^^^^^^^^^^^^ K06011
}

fun unbound(setting: Setting): Int {
    val fixed = Setting::fixed
    return fixed.of(setting) + Setting::level.of(setting) + fixed(setting) + fixed.get(setting)
}

fun function(): Int {
    val reference = ::double
    println(reference.name + ::double.name)
    val chosen = if (reference(1) > 1) ::double else reference
    return (::double)(1) + reference(2) + reference.invoke(3) + reference.let { it(4) } + chosen(5)
}
