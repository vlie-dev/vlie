//! tests: K22006 nullable-bound-and-capture-missing-null
//! verdict: kotlinc 2.5.0 reject h=51836d2afcef108d NO_ELSE_IN_WHEN@11:46 NO_ELSE_IN_WHEN@17:60 NO_ELSE_IN_WHEN@23:58 NO_ELSE_IN_WHEN@29:56 NO_ELSE_IN_WHEN@35:66

sealed class S
class A : S()
class B : S()

class BoxNull<T : S?>(val v: T)
class BoxOpt<T : S>(val v: T?)

fun <T : S?> missingNullOnBound(x: T): Int = when (x) {
    //~^ K22006 nullable-bound-and-capture-missing-null
    is A -> 1
    is B -> 2
}

fun <T : S?, U : T> missingNullOnChainedBound(x: U): Int = when (x) {
    //~^ K22006 nullable-bound-and-capture-missing-null
    is A -> 1
    is B -> 2
}

fun missingNullOnStarNullableBound(b: BoxNull<*>): Int = when (b.v) {
    //~^ K22006 nullable-bound-and-capture-missing-null
    is A -> 1
    is B -> 2
}

fun missingNullOnStarNullableProp(b: BoxOpt<*>): Int = when (b.v) {
    //~^ K22006 nullable-bound-and-capture-missing-null
    is A -> 1
    is B -> 2
}

fun missingNullOnOutCaptureNullableProp(b: BoxOpt<out S>): Int = when (b.v) {
    //~^ K22006 nullable-bound-and-capture-missing-null
    is A -> 1
    is B -> 2
}
