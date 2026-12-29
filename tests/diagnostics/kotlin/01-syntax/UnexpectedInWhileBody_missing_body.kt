//! verdict: kotlinc 2.4.20 reject h=ffcc4368e4c98451 SYNTAX@4:1 SYNTAX@7:15
fun whileLoop(x: Boolean) {
    while (x)
} //~ K01040 missing-body

fun whileLoopBeforeDeclaration(x: Boolean) {
    while (x) val y = 1 //~ K01040 missing-body
}

fun emptyStatementIsABody(x: Boolean) {
    while (x);
}
