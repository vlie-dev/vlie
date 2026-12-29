//! tests: K10004 nullable-chained-bounds-contradiction
//! verdict: kotlinc 2.4.20 reject h=cee6514c138d3c03 ARGUMENT_TYPE_MISMATCH@8:19
class Box<T>(var value: T)

fun <A, B : A?> link(a: Box<A>, b: B) {}

fun useIt(strings: Box<String>) {
    link(strings, 1)
 // ^^^^^^^^^^^^^^^^ K10004
}
