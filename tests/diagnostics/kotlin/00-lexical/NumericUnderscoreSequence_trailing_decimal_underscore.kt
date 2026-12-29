//! tests: K00014 trailing-decimal-underscore
//! verdict: kotlinc 2.4.20 reject h=149459ac198a8485 ILLEGAL_UNDERSCORE@4:9 INT_LITERAL_WITH_LEADING_ZEROS@6:16
//! tests: K00014 continues-after-report
val n = 1_0_
     // ^^^^ K00014
val recovery = 01 //~ K00035
