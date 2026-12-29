//! verdict: kotlinc 2.4.20 accept h=455ac07c4cc2a121
//! expect: none
// ===== file: Outcome.kt =====
package outcome

class Outcome<out T>(val value: T)

fun <T, R> Outcome<T>.map(transform: (T) -> R): Outcome<R> =
    Outcome(transform(value))

// ===== file: Types.kt =====
package sample

import outcome.Outcome

typealias Source = () -> Outcome<String>
typealias Handler = (String) -> String

fun interface Filter : (Handler) -> Handler

// ===== file: Adapter.kt =====
package sample

import outcome.map

fun Source.mapDirect(): String = invoke().map { it }.value

fun Source.asFilter() = Filter { next ->
    { request ->
        invoke().map { value -> next(value + request) }.value
    }
}
