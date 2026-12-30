//! verdict: kotlinc 2.4.20 reject h=8bc96fe64ad97063 UNRESOLVED_REFERENCE@8:23 UNRESOLVED_REFERENCE@23:22 UNRESOLVED_REFERENCE@29:18 UNRESOLVED_REFERENCE@40:47 UNRESOLVED_REFERENCE@40:58
//! tests: K06004 unresolved-local-outside-its-declaring-scope
// A local is in scope from its declaration to the end of the block that
// declares it, so a read above the declaration, after the block closes, in
// another branch or outside the lambda or loop that declares it finds no
// such name, in a body of many sequential locals.
fun f(c: Boolean): Int {
    var before: Int = later
                   // ^^^^^ K06004
    val later = 1
    if (c) {
        val inner = 2
        before += inner
    }
    val v0 = before
    val v1 = v0 + 1
    val v2 = v1 + 1
    val v3 = v2 + 1
    val v4 = v3 + 1
    val v5 = v4 + 1
    val v6 = v5 + 1
    val v7 = v6 + 1
    var after: Int = inner + v7
                  // ^^^^^ K06004
    if (c) {
        val branch = 3
        after += branch
    } else {
        after += branch
              // ^^^^^^ K06004
    }
    val block = {
        val captured = 4
        captured + v7
    }
    while (after < 0) {
        val looped = 5
        after += looped
    }
    return before + later + after + block() + captured + looped
                                           // ^^^^^^^^ K06004
                                                      // ^^^^^^ K06004
}
