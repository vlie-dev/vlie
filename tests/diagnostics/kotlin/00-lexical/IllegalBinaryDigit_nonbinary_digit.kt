//! tests: K00015 nonbinary-digit
//! verdict: kotlinc 2.4.20 reject h=194290ee4b3419e6 INT_LITERAL_OUT_OF_RANGE@4:9 INT_LITERAL_WITH_LEADING_ZEROS@6:16
//! tests: K00015 continues-after-report
val n = 0b1201
     // ^^^^^^ K00015
val recovery = 01 //~ K00035
