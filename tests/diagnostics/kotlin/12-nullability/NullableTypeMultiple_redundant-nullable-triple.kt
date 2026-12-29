//! verdict: kotlinc 2.4.20 accept h=c83e2d49024dc8c4 REDUNDANT_NULLABLE@3:17
//! tests: K12012 redundant-nullable-triple
fun f(a: String???) {}
//              ^ K12012
//               ^ K12012
