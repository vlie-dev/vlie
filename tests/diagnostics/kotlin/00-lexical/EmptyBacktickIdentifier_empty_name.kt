//! tests: K00032 empty-name
//! verdict: kotlinc 2.4.20 reject h=0fcea84333629162 SYNTAX@4:6 INT_LITERAL_WITH_LEADING_ZEROS@6:16
//! tests: K00032 continues-after-report
val `` = 1
 // ^^ K00032
val recovery = 01 //~ K00035
