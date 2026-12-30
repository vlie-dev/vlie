//! expect: none
//! verdict: kotlinc 2.4.20 accept h=03c422217ec108e7
import kotlin.reflect.KCallable
import kotlin.reflect.KClass
import kotlin.reflect.KProperty

class GroupState<S>(val state: S)

class Grouped<K, V> {
    fun <S, R> mapGroups(block: (K, Iterator<V>, GroupState<S>) -> R): R = TODO()
    fun <S, R> mapGroups(timeout: Int, block: (K, Iterator<V>, GroupState<S>) -> R): R = TODO()
}

fun runGrouped(group: Grouped<String, Int>): Int =
    group.mapGroups(1) { key, values, state: GroupState<Int> ->
        key.length + values.next() + state.state
    }

class Box<T>(val v: T)

inline fun <reified F : Box<*>, OUT : Any> members(fn: (String, F) -> OUT): List<OUT> = emptyList()

val mixedA = members { p, s: Box<Int> -> p to s.v }
val mixedB = members { p, _: Box<*> -> p.length }

object Stability {
    fun check(value: String): Boolean = value.isEmpty()
}

class Checker(val check: (String) -> Boolean = Stability::check)

class Request private constructor(val path: String) {
    class Builder {
        var path: String = ""
    }

    companion object {
        inline operator fun invoke(block: Builder.() -> Unit): Request =
            make(Builder().apply(block).path)

        @PublishedApi
        internal fun make(path: String): Request = Request(path)
    }
}

class Loader(val name: String, val strict: Boolean) {
    class Builder {
        fun add(value: String) {}
        fun build(): Loader = Loader("a", true)
    }

    companion object {
        inline operator fun invoke(block: Builder.() -> Unit): Loader =
            Builder().apply(block).build()
    }
}

fun buildRequest(): Request = Request { path = "a" }
fun buildLoader(): Loader = Loader { add("a") }

class Sample {
    fun publicFn(): Boolean = true
    fun foo(): Int = 1
    val title: String = ""
}

internal fun KCallable<*>.isPublicCallable(): Boolean = true
internal fun KClass<*>.isPublicCallable(): Boolean = false

class BitwiseOps {
    fun allClear(v: Int): Int = v
}

infix fun KProperty<*>.bits(block: BitwiseOps.() -> Int): Int = BitwiseOps().block()

fun checkCallableRefs(): Int {
    val ok: Boolean = Sample::publicFn.isPublicCallable()
    val f = Sample::foo
    val n = f.name.length
    val r = Sample::title bits { allClear(123) }
    return if (ok) n + r else 0
}
