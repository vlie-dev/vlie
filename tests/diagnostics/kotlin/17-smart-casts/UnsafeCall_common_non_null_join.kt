//! verdict: kotlinc 2.4.20 accept h=99d5f6a5849f53db
//! expect: none
//! tests: K12004 common-non-null-join
open class Counter(val count: Int)
class First : Counter(1)
class Second : Counter(2)

fun distinctAssignments(flag: Boolean, initial: Counter?): Int {
    var counter = initial
    if (flag) {
        counter = First()
    } else {
        counter = Second()
    }
    return counter.count
}

fun typeTestAndAssignment(initial: Counter?): Int {
    var counter = initial
    if (counter !is First) {
        counter = Second()
    }
    return counter.count
}

interface Marker

fun nonNullIntersection(initial: Counter?, next: Counter?): Int {
    var counter = initial
    if (next is Marker) {
        if (counter == null) {
            counter = next
        }
        return counter.count
    }
    return 0
}

fun <T : Counter?> definitelyNonNullAssignment(initial: Counter?, next: T & Any): Int {
    var counter = initial
    if (counter == null) {
        counter = next
    }
    return counter.count
}
