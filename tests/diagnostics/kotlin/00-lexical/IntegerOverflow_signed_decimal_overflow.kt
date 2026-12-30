//! verdict: kotlinc 2.5.0 reject h=cf194f1d5f7d8923 INT_LITERAL_OUT_OF_RANGE@3:9
//! tests: K00016 signed-decimal-overflow
val n = 99999999999999999999
     // ^^^^^^^^^^^^^^^^^^^^ K00016
