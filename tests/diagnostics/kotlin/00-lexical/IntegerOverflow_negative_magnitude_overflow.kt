//! verdict: kotlinc 2.4.20 reject h=e38626682431dd06 INT_LITERAL_OUT_OF_RANGE@3:10
//! tests: K00016 negative-magnitude-overflow
val a = -9223372036854775808L //~ K00016
