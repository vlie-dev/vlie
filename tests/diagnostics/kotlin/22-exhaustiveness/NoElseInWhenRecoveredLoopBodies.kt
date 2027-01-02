//! tests: K22006 recovered-loop-bodies
//! verdict: kotlinc 2.5.0 reject h=6aa68fc262cadf57 SYNTAX@5:10 ITERATOR_AMBIGUITY@7:5 SYNTAX@7:8 ASSIGNMENT_IN_EXPRESSION_CONTEXT@9:12 SYNTAX@9:17 ASSIGNMENT_IN_EXPRESSION_CONTEXT@12:15 ITERATOR_AMBIGUITY@12:15 SYNTAX@12:20
fun f(n: Int) {
    var x = n
    while when (n) { 1 -> Unit }
      // ^ K01007
    for when (n) { 1 -> Unit }
    // ^ K01007
    while (x = 1 when (n) { 1 -> Unit }
        // ^^^^^ K01065
             // ^ K01001
    for (i in x = 1 when (n) { 1 -> Unit }
           // ^^^^^ K01065
           // ^^^^^ K06004
                // ^ K01001
}
