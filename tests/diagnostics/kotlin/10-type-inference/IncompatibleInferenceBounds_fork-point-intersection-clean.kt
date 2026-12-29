//! expect: none
//! verdict: kotlinc 2.4.20 accept h=5fab03b24699393a
//! tests: K10004 fork-point-intersection-clean
// With no disambiguating argument, a smart-cast intersection `B & A<T>`
// tries the smart-cast component `B` before the declared `A<T>`, matching K2.
interface A<E>
interface B : A<Int>

fun <F> one(a: A<F>): F = TODO()

fun <T> useSmartCast(a: A<T>) {
    if (a is B) {
        val r = one(a)
        val i: Int = r
    }
}
