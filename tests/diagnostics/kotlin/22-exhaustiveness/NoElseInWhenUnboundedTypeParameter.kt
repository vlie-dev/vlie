//! verdict: kotlinc 2.5.0 reject h=2f649e00bc3c5908 NO_ELSE_IN_WHEN@4:32 NO_ELSE_IN_WHEN@9:37 NO_ELSE_IN_WHEN@14:36
class Box<T>(val v: T)

fun <T> unbounded(x: T): Int = when (x) {
//                             ^^^^ K22006 unbounded-type-parameter-missing-null
    is Any -> 1
}

fun <T, U : T> chained(x: U): Int = when (x) {
//                                  ^^^^ K22006 unbounded-type-parameter-missing-null
    is Any -> 1
}

fun starCaptured(b: Box<*>): Int = when (b.v) {
//                                 ^^^^ K22006 unbounded-type-parameter-missing-null
    is Any -> 1
}
