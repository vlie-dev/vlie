//! verdict: kotlinc 2.4.20 accept h=0494cc6ffe13fb7e
//! tests: K10003 infer-literals
//! expect: none
fun intLiteral() = 42
fun boolLiteral() = true
fun charLiteral() = 'x'
fun stringLiteral() = "hello"
fun unitLiteral(): Unit {}
