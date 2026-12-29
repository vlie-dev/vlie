//! verdict: kotlinc 2.4.20 reject h=a7f381899df6f61a INT_LITERAL_OUT_OF_RANGE@3:10 INT_LITERAL_OUT_OF_RANGE@4:10
//! tests: K00011 empty-radix-before-punctuation
val a = (0x) //~ K00011
val b = (0b) //~ K00011
