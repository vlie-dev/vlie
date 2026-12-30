//! verdict: kotlinc 2.4.20 reject h=9b9fb0de3f93f1da UNSAFE_OPERATOR_CALL@3:40
//! tests: K12005 unsafe-comparison-on-nullable
fun less(a: Int?, b: Int): Boolean = a < b
                                  // ^ K12005
