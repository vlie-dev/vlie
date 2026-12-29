//! tests: K00011 bare-hex-prefix
//! tests: K00016 malformed-radix
//! verdict: kotlinc 2.4.20 reject h=4947bc9da3f57c4a INT_LITERAL_OUT_OF_RANGE@5:9 INT_LITERAL_WITH_LEADING_ZEROS@7:16
//! tests: K00011 continues-after-report
val n = 0x
     // ^^ K00011
val recovery = 01 //~ K00035
