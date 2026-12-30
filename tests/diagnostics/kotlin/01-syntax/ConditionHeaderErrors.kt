//! tests: K01007 code-after-the-fault
//! tests: K01011 code-after-the-fault
//! tests: K01022 code-after-the-fault
//! at: K01011@12:56 K01040@12:71 K06004@15:37 K22004@15:37 K01006@15:41 K01021@15:52 K01073@15:55
//! verdict: kotlinc 2.4.20 reject h=8a555fca25ee6380 SYNTAX@7:28 SYNTAX@11:30 SYNTAX@12:56 SYNTAX@12:71 SYNTAX@13:33 SYNTAX@14:27 NO_ELSE_IN_WHEN@15:37 SYNTAX@15:41 UNRESOLVED_REFERENCE@15:42 SYNTAX@15:52 EXPRESSION_EXPECTED@16:43 SYNTAX@16:55 UNRESOLVED_REFERENCE@16:56 SYNTAX@19:21 SYNTAX@20:27 SYNTAX@21:36 SYNTAX@22:25
// A header that misses a token keeps the statement after it.
fun missingWhile() { do { } //~ K01011 missing-while
    val next = 1
    println(next)
}
fun nothingAfterDo() { do { } } //~ K01011 nothing-after-do
fun semicolonBeforeWhile(flag: Boolean) { do println(1); while (flag) }
fun whileWithoutParens() { while { } } //~ K01007 while-without-parens
fun ifWithoutParens() { if { } } //~ K01007 if-without-parens
fun whenWithoutParens(value: Int) { when value { 1 -> println(1) } }
fun doWhileWithoutParens(flag: Boolean) { do { } while flag //~ K01007 do-while-without-parens
    println(1)
}
fun emptyIf() { if () { } } //~ K01022 empty-if
fun emptyWhile() { while () { } } //~ K01022 empty-while
fun emptyDoWhile() { do { } while () } //~ K01022 empty-do-while
fun emptyWhen() { when () { else -> println(1) } } //~ K01022 empty-when
fun after() {}
