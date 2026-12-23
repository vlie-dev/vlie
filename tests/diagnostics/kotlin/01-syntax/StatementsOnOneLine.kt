//! verdict: kotlinc 2.4.20 reject h=48ce13d8c068fd81 SYNTAX@3:29 SYNTAX@4:20 SYNTAX@5:31 SYNTAX@6:35 SYNTAX@8:14 SYNTAX@13:14 SYNTAX@17:7
fun separated() { val a = 1; val b = 2; a + b }
fun properties() { val a = 1 val b = 2 } //~ K01073 second-property
fun literals() { 1 2 3 } //~ K01073 second-literal
fun lambda() { val pair = { 1 2 } } //~ K01073 second-value-in-a-lambda
fun localClass() { class Local {} println(1) } //~ K01073 call-after-a-class
class Members {
    val a = 1 val b = 2 //~ K01073 second-member
    fun f() {} fun g() {}
    val c = 3; val d = 4
    val e get() = 5
}
val first = 1 val second = 2 //~ K01073 second-top-level-property
fun lines() {
    val a = 1 // a comment
    val b = 2 /*
    */ val c = 3 //~ K01073 a-line-break-in-a-comment-ends-no-line
    if (a > b) println(a) else println(b)
}
