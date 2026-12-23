//! verdict: kotlinc 2.4.20 reject h=29ce51cccc6fa935 RETURN_TYPE_MISMATCH@2:38 SYNTAX@3:1 SYNTAX@3:4
fun equal(a: Int, b: Int): Boolean = a
== b
//~^ K01020 comparison-starts-line
//~^^ K01020 right-operand
