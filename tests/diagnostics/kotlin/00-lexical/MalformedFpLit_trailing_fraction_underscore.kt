//! tests: K00017 trailing-fraction-underscore
//! verdict: kotlinc 2.4.20 reject h=ae67eabf09f2463d ILLEGAL_UNDERSCORE@5:16 ILLEGAL_UNDERSCORE@7:17 INT_LITERAL_WITH_LEADING_ZEROS@9:16
//! tests: K00017 continues-after-report
//! tests: K00017 whole-part-trailing-underscore
val trailing = 1.5_
//             ^^^^ K00017
val beforeDot = 1_.5
//              ^^^^ K00017
val recovery = 01 //~ K00035
