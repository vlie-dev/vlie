//! verdict: kotlinc 2.4.20 accept h=4ec575271edbba04 REDUNDANT_NULLABLE@3:31
//! tests: K12012 redundant-nullable-suspend-paren
fun f(a: (suspend () -> Unit)??) {}
//                            ^ K12012
