//! verdict: kotlinc 2.4.20 reject h=474486f88bfdf963 UNSAFE_OPERATOR_CALL@3:35
//! tests: K12005 unsafe-arithmetic-on-nullable
fun add(a: Int?, b: Int): Int = a + b
                             // ^ K12005
