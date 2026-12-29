//! verdict: kotlinc 2.4.20 reject h=2bc6442d878c14ab SYNTAX@2:19 INITIALIZER_TYPE_MISMATCH@5:26
class A(val a: Int {}
//~^ K01001 class-parameter-list

fun after() { val x: Int = "" }
//~^ K08001
