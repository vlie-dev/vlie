//! verdict: kotlinc 2.4.20 reject h=3be5f72da96eeba7 SYNTAX@5:1 SYNTAX@8:19
// A loop at the end of a block has no body. The brace closes the block.
fun forLoop(xs: List<Int>) {
    for (x in xs)
} //~ K01041 missing-body

fun forLoopBeforeDeclaration(xs: List<Int>) {
    for (x in xs) val y = 1 //~ K01041 missing-body
}

fun emptyStatementIsABody(xs: List<Int>) {
    for (x in xs);
}
