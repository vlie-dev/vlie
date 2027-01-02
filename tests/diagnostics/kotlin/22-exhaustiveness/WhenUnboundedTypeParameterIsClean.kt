//! tests: K22006 unbounded-type-parameter-covered
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=f5f5bae10f8f816f SENSELESS_COMPARISON@18:5 USELESS_IS_CHECK@22:5
class Box<T>(val v: T)

fun <T> unbounded(x: T): Int = when (x) {
    is Any -> 1
    null -> 2
}

fun <T, U : T> chained(x: U): Int = when (x) {
    is Any -> 1
    null -> 2
}

fun starCaptured(b: Box<*>): Int = when (b.v) {
    is Any -> 1
    null -> 2
}

fun <T> definitelyNonNull(x: T & Any): Int = when (x) {
    is Any -> 1
}
