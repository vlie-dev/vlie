//! verdict: kotlinc 2.4.20 reject h=63096cc1f8253652 MUST_BE_INITIALIZED@2:1 SYNTAX@2:12 SYNTAX@2:13 SYNTAX@2:15 SYNTAX@5:1 SYNTAX@5:1 INITIALIZER_TYPE_MISMATCH@5:26
val a: (Int = 1
//~^ K01001 parenthesized-type

fun after() { val x: Int = "" }
//~^ K08001
