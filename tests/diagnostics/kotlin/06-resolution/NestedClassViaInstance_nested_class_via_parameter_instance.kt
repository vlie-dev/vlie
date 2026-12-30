//! verdict: kotlinc 2.4.20 reject h=cf81867492dfdaed UNRESOLVED_REFERENCE@8:14
//! tests: K06006 nested-class-via-parameter-instance
class Box {
    class Handle
}

fun grab(b: Box): Any {
    return b.Handle
        // ^^^^^^^^ K06006
}
