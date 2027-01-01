//! expect: none
//! language-version: 2.5
//! tests: K01020 parenthesized-receiver
//! tests: K01024 pattern-in-body
//! verdict: kotlinc 2.5.0 accept h=825f776e3b2927d1
data class Two(val first: Int, val second: Int)

val (Int).twice get() = this * 2

val <T> (T & Any).self get() = this

class Holder(pair: Two) {
    val (Int?).isNone get() = this == null

    init {
        val (first, second) = pair
        println(first + second)
    }

    val sum = run {
        (val first, val second) = pair
        first + second
    }
}
