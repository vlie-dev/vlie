//! verdict: kotlinc 2.4.20 reject h=e52185ee0fd7ef09 UNRESOLVED_REFERENCE_WRONG_RECEIVER@25:20 UNRESOLVED_REFERENCE_WRONG_RECEIVER@54:26
// A callable reference that no function type is expected of has its
// reflective class: a mutable property's is a `KMutableProperty`. A type
// parameter expects none either, so a generic call gives the class back.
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

fun <T> same(value: T): T = value

fun <T, R> applied(value: T, block: (T) -> R): R = block(value)

fun generic(setting: Setting): Int {
    same(setting::level).set(1)
    same(same(Setting::level)).set(setting, 2)
    listOf(Setting::level).first().set(setting, 3)
    applied(setting::level) { it.set(4) }
    println(same(::double).name)
    val converted: (Int) -> Int = same(::double)
    val all: List<(Int) -> Int> = listOf(::double)
    val mixed = listOf(setting::fixed, setting::level)
    same(setting::fixed).reset()
 // ^^^^^^^^^^^^^^^^^^^^^^^^^^^^ K06011
    return converted(5) + all.first()(6) + mixed.first().read()
}
