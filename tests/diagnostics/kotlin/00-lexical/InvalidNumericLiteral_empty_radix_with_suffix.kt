//! verdict: kotlinc 2.4.20 reject h=37362510efd1ee8e INT_LITERAL_OUT_OF_RANGE@3:9 INT_LITERAL_OUT_OF_RANGE@4:9
//! tests: K00011 empty-radix-with-suffix
val a = 0xL //~ K00011
val b = 0bu //~ K00011
