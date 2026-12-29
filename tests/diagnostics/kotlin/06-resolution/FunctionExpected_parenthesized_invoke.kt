//! tests: K06007 parenthesized-invoke
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=5971752755c4803d
class Scope(val size: Int)

fun direct(scope: Scope, measure: Scope.() -> Int): Int = scope.(measure)()

fun withArgument(scope: Scope, grow: Scope.(Int) -> Int): Int = scope.(grow)(2)

fun fallback(first: (Scope.() -> Int)?, second: Scope.() -> Int): Int = Scope(1).(first ?: second)()

fun safe(scope: Scope?, measure: Scope.() -> Int): Int? = scope?.(measure)()
