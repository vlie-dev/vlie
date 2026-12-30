//! expect: none
//! verdict: kotlinc 2.4.20 accept h=e5d3fd4c0151b1fb
import kotlin.reflect.KProperty

object Filters {
    @JvmName("scalarRegexExt")
    fun KProperty<String?>.regex(pattern: String): String = pattern

    @JvmName("iterableRegexExt")
    fun KProperty<Iterable<String?>>.regex(pattern: String): String = pattern

    fun forward(p: KProperty<String?>, pattern: String): String = p.regex(pattern)
}

typealias Validation<T> = (T) -> Boolean
typealias Validator<T> = (T) -> String?

fun <T> Validation<T>.check(value: T): Boolean = this(value)

@JvmName("checkValidator")
fun <T> Validator<T>.check(value: T): String? = this(value)

fun <P : Any> validate(validation: Validator<P>?, value: P): String? =
    validation?.check(value)

fun <A, B, R> ((A, B) -> R).partial(a: A): (B) -> R = { b -> this(a, b) }
fun <A, B, C, R> ((A, B, C) -> R).partial(a: A): (B, C) -> R = { b, c -> this(a, b, c) }

fun <A, B, R> applyPartial(fn: (A, B) -> R, a: A): (B) -> R = fn.partial(a)
