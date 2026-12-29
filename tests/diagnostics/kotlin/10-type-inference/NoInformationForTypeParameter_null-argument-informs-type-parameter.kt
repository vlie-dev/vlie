//! verdict: kotlinc 2.4.20 accept h=06e2465831c5d6aa
//! tests: K10003 null-argument-informs-type-parameter
//! expect: none
sealed interface Outcome<out V, out E>

class Success<out V>(val value: V) : Outcome<V, Nothing>

class Failure<out E>(val error: E) : Outcome<Nothing, E>

fun <V> ok(value: V): Outcome<V, Nothing> = Success(value)

fun <E> err(error: E): Outcome<Nothing, E> = Failure(error)

object Problem

fun alone(): Outcome<Nothing?, Nothing> = ok(null)

fun mixed(): Int = listOf(ok(null), err(Problem), ok(1)).size

fun nullable(): List<Int?> = listOf(1, null)

class Suite {
    class Nested {
        fun nested(): Int = listOf(ok(null), ok(1)).size
    }
}

class Settings

fun Settings.addNullableListener(key: String, callback: (Int?) -> Unit): Int = 0

fun <T> Settings.listenerTest(defaultValue: T, otherValue: T, add: Settings.(String, T, (T) -> Unit) -> Int) {}

fun Settings.nullableListener() = listenerTest(null, 1) { key, _, block -> addNullableListener(key, block) }
