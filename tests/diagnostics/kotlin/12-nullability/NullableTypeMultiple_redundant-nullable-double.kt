//! verdict: kotlinc 2.4.20 accept h=471108f32d052db4 REDUNDANT_NULLABLE@3:17
//! tests: K12012 redundant-nullable-double
fun f(a: String??) {}
//              ^ K12012
