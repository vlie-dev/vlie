//! tests: K00035 leading-zero-integer
//! verdict: kotlinc 2.4.20 reject h=a5fe52f3ff1b4976 INT_LITERAL_WITH_LEADING_ZEROS@4:9 INT_LITERAL_WITH_LEADING_ZEROS@6:16
//! tests: K00035 continues-after-report
val n = 0123
     // ^^^^ K00035
val recovery = 01 //~ K00035
