//! expect: none
//! verdict: kotlinc 2.4.20 accept h=17d294d0d32525cd
import kotlin.reflect.KProperty1

sealed class Validated<out E, out A> {
    data class Invalid<out E>(val error: E) : Validated<E, Nothing>()
    data class Valid<out A>(val value: A) : Validated<Nothing, A>()
}

inline fun <E, A, B> Validated<E, A>.flatMapVal(f: (A) -> Validated<E, B>) = when (this) {
    is Validated.Invalid -> this
    is Validated.Valid -> f(this.value)
}

fun <E, A, B, C> ap(a: Validated<E, A>, b: Validated<E, B>, f: (A, B) -> C): Validated<E, C> = TODO()

fun checkValidated(v1: Validated<String, Int>, v2: Validated<String, String>): Validated<String, Pair<Int, Int>> {
    val a = v1.flatMapVal { Validated.Valid(it + 1) }
    val b = v2.flatMapVal { Validated.Valid(it.length) }
    return ap(a, b) { x, y -> Pair(x, y) }
}

class Path<E, T>(val property: KProperty1<E, Iterable<T>?>) {
    val posOp: Path<E, T> get() = this
}

val <T> KProperty1<out Any?, Iterable<T>?>.colProperty: Path<out Any?, T> get() = Path(this)
val <T> KProperty1<out Any?, Iterable<T>?>.posOp: Path<out Any?, T> get() = colProperty.posOp

interface Flag<T : Any>
interface EnumFlag<T : Enum<T>> : Flag<T>
enum class Mode { A }
class MyEnumFlag : EnumFlag<Mode>

class Flags {
    inline fun <reified F : EnumFlag<T>, T : Enum<T>> override(
        value: T,
        noinline matcher: (F) -> Boolean = { true },
    ): Flags = this
}

fun checkExplicitEnumBound(f: Flags, m: (Flag<Mode>) -> Boolean): Flags =
    f.override<MyEnumFlag, Mode>(Mode.A, m)

inline fun <reified T : Any> T?.encodeReified(): String = this?.toString() ?: ""
inline fun <reified T : Any> wrapReified(meta: T? = null): String = meta.encodeReified()
