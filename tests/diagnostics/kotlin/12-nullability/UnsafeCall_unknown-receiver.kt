//! verdict: kotlinc 2.4.20 reject h=f8db5a8c376b1558 UNRESOLVED_REFERENCE@9:10 UNRESOLVED_REFERENCE@12:5 UNRESOLVED_REFERENCE@13:7 ITERATOR_AMBIGUITY@14:15 COMPONENT_FUNCTION_AMBIGUITY@15:18 COMPONENT_FUNCTION_AMBIGUITY@15:18 UNRESOLVED_REFERENCE@16:16
//! tests: K12004 unknown-receiver
//! tests: K12005 unknown-receiver
//! tests: K12006 unknown-receiver
//! tests: K12008 unknown-receiver
//! tests: K12009 unknown-receiver
//! tests: K12010 unknown-receiver
//! tests: K12011 unknown-receiver
fun f(x: Missing?) { //~ K06001
    x.toString()
    x + 1
    x()
    x infixName 1
    for (a in x) {}
    val (a, b) = x
    val r = x::f
}
