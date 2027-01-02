//! expect: none
//! tests: K22006 nullable-bound-and-capture-covered
//! verdict: kotlinc 2.5.0 accept h=cc8457bc28a2aa2f

sealed class S
class A : S()
class B : S()

class BoxNull<T : S?>(val v: T)
class BoxOpt<T : S>(val v: T?)

fun <T : S?> coveredBound(x: T): Int = when (x) {
    is A -> 1
    is B -> 2
    null -> 3
}

fun <T : S?, U : T> coveredChainedBound(x: U): Int = when (x) {
    is A -> 1
    is B -> 2
    null -> 3
}

fun <T : S?> coveredDefinitelyNonNull(x: T & Any): Int = when (x) {
    is A -> 1
    is B -> 2
}

fun coveredStarNullableBound(b: BoxNull<*>): Int = when (b.v) {
    is A -> 1
    is B -> 2
    null -> 3
}

fun coveredStarNullableProp(b: BoxOpt<*>): Int = when (b.v) {
    is A -> 1
    is B -> 2
    null -> 3
}

fun coveredOutCaptureNullableProp(b: BoxOpt<out S>): Int = when (b.v) {
    is A -> 1
    is B -> 2
    null -> 3
}

fun <T : S> useSiteNullableWithNonNullBound(x: T?): Int = when (x) {
    is A -> 1
    is B -> 2
}
