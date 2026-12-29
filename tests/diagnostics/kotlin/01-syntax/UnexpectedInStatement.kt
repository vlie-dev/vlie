//! tests: K01021 code-after-the-fault
//! verdict: kotlinc 2.4.20 reject h=15a0ec232b103a6b SYNTAX@5:26 SYNTAX@7:20 SYNTAX@8:22
// A token that starts no statement is skipped, whatever encloses the block. The
// language reads `;;` as one token, which separates nothing.
fun strayParenthesis() { ) } //~ K01021 stray-parenthesis
class Members {
    fun member() { ] } //~ K01021 in-a-member
    init { println(1);; } //~ K01021 double-semicolon
}
fun after() { println(2); }
