//! expect: none
//! verdict: kotlinc 2.4.20 accept h=ac2ff215da8b1363
// A soft keyword between two operands is the name of an infix function.
infix fun Int.out(other: Int) = this + other
infix fun Int.by(other: Int) = this * other
infix fun Int.where(other: Int) = this - other

val infixOut = 1 out 2
val infixBy = 1 by 2
val infixWhere = 1 where 2

fun String?.orDash(): String = this ?: "-"

// `?::` is a nullable receiver type before `::`.
val nullableReference = String?::orDash
val safeKeywordReference = "a"::length

fun add(first: Int, block: () -> Int): Int = first + block()

// A lambda on the line after the `)` is the last argument of the call.
fun lambdaOnTheNextLine() {
    println(add(1)
    { 2 })
}
