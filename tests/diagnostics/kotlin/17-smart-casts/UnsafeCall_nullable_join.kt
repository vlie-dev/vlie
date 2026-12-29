//! verdict: kotlinc 2.4.20 reject h=856c3cc3147ea5b1 UNSAFE_CALL@9:19 UNSAFE_CALL@20:23 UNSAFE_CALL@31:23
open class Counter(val count: Int)

fun <T : Counter?> nullableBound(initial: Counter?, next: T): Int {
    var counter = initial
    if (counter == null) {
        counter = next
    }
    return counter.count //~ K12004 nullable-join
}

interface Marker

fun nullableIntersection(initial: Counter?, next: Counter?): Int {
    var counter = initial
    if (next is Marker?) {
        if (counter == null) {
            counter = next
        }
        return counter.count //~ K12004 nullable-join
    }
    return 0
}

inline fun <T : Counter?, reified U : Marker?> nullableBoundsIntersection(initial: Counter?, next: T): Int {
    var counter = initial
    if (next is U) {
        if (counter == null) {
            counter = next
        }
        return counter.count //~ K12004 nullable-join
    }
    return 0
}
