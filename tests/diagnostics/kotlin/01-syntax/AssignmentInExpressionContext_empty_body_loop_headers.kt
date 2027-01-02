//! tests: K01065 empty-body-loop-recovery
//! verdict: kotlinc 2.5.0 reject h=9af27335ea234b7a ASSIGNMENT_IN_EXPRESSION_CONTEXT@5:12 ASSIGNMENT_IN_EXPRESSION_CONTEXT@7:15 ASSIGNMENT_IN_EXPRESSION_CONTEXT@9:15 ITERATOR_AMBIGUITY@9:15 INITIALIZER_TYPE_MISMATCH@12:18
fun f(initial: Int) {
    var x = initial
    while (x = 1);
        // ^^^^^ K01065 empty-body-loop-headers
    do while (x = 2)
           // ^^^^^ K01065 empty-body-loop-headers
    for (i in x = 3);
           // ^^^^^ K01065 empty-body-loop-headers
           // ^^^^^ K06004
    val bad: Int = "text" //~ K08001
}
