//! verdict: kotlinc 2.5.0 reject h=98d123bf16f51c42 NO_ELSE_IN_WHEN@3:12 NO_ELSE_IN_WHEN@5:15 NO_ELSE_IN_WHEN@7:15 NO_ELSE_IN_WHEN@9:20
fun f(n: Int, xs: List<Int>, pairs: List<Pair<Int, Int>>) {
    while (when (n) { 1 -> false });
        // ^^^^ K22006 empty-body-loop-headers
    do while (when (n) { 1 -> false })
           // ^^^^ K22006 empty-body-loop-headers
    for (x in when (n) { 1 -> xs });
           // ^^^^ K22006 empty-body-loop-headers
    for ((a, b) in when (n) { 1 -> pairs });
                // ^^^^ K22006 empty-body-loop-headers
}
