//! verdict: kotlinc 2.4.20 reject h=44086f0902433e5a INT_LITERAL_OUT_OF_RANGE@3:9 INT_LITERAL_WITH_LEADING_ZEROS@4:9
//! tests: K00016 continues-after-overflow
val a = 9223372036854775808 //~ K00016
val b = 01 //~ K00035
