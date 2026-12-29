//! tests: K00034 signed-lowercase-suffix
//! verdict: kotlinc 2.4.20 reject h=c1b24254a41c4099 WRONG_LONG_SUFFIX@4:11 INT_LITERAL_WITH_LEADING_ZEROS@6:16
//! tests: K00034 continues-after-report
val n = 10l
     // ^^^ K00034
val recovery = 01 //~ K00035
