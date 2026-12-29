//! verdict: kotlinc 2.4.20 reject h=828e76e6edd5d81c INT_LITERAL_WITH_LEADING_ZEROS@3:9
//! tests: K00035 grouped-leading-zero
val a = 0_1 //~ K00035
