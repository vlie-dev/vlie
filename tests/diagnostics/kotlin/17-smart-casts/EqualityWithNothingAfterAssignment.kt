//! tests: K12004 assigned-operand
//! verdict: kotlinc 2.5.0 reject h=df721b91402715bf UNSAFE_CALL@7:36
// The right operand assigns the place that the left one read, so the
// comparison tells nothing of its value.
fun assigned(first: String?, n: Nothing?) {
    var x = first
    if (x != run { x = null; n }) x.length //~ K12004 assigned-operand
}
