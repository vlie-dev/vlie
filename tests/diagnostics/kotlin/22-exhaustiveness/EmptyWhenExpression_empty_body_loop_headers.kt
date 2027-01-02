//! verdict: kotlinc 2.5.0 reject h=6aee977af0a3e729 CONDITION_TYPE_MISMATCH@3:12 NO_ELSE_IN_WHEN@3:12 CONDITION_TYPE_MISMATCH@5:15 NO_ELSE_IN_WHEN@5:15 ITERATOR_MISSING@7:15 NO_ELSE_IN_WHEN@7:15 COMPONENT_FUNCTION_AMBIGUITY@10:20 COMPONENT_FUNCTION_AMBIGUITY@10:20 ITERATOR_MISSING@10:20 NO_ELSE_IN_WHEN@10:20
fun f(n: Int) {
    while (when (n) {});
        // ^^^^^^^^^^^ K22004 empty-body-loop-headers
    do while (when (n) {})
           // ^^^^^^^^^^^ K22004 empty-body-loop-headers
    for (x in when (n) {});
           // ^^^^^^^^^^^ K22004 empty-body-loop-headers
           // ^^^^^^^^^^^ K06004
    for ((a, b) in when (n) {});
                // ^^^^^^^^^^^ K22004 empty-body-loop-headers
                // ^^^^^^^^^^^ K06004
}
