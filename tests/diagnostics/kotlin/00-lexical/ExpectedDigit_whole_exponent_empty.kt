//! tests: K00013 whole-exponent-empty
//! verdict: kotlinc 2.4.20 reject h=4cad5a1f712bb89c FLOAT_LITERAL_OUT_OF_RANGE@4:9 INT_LITERAL_WITH_LEADING_ZEROS@6:16
//! tests: K00013 continues-after-report
val n = 1e
     // ^^ K00013
val recovery = 01 //~ K00035
