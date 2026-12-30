//! verdict: kotlinc 2.5.0 accept h=a7416272d01d3730 REDUNDANT_NULLABLE@3:17
//! tests: K12012 redundant-nullable-receiver-function-type
fun f(a: String??.() -> Unit) {}
//              ^ K12012
