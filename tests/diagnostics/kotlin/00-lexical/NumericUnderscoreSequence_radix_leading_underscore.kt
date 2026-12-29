//! verdict: kotlinc 2.4.20 reject h=b879b4ce48c326b5 ILLEGAL_UNDERSCORE@4:9 ILLEGAL_UNDERSCORE@5:9 ILLEGAL_UNDERSCORE@6:9 ILLEGAL_UNDERSCORE@7:9
//! tests: K00014 radix-leading-underscore
//! tests: K00014 underscore-only-radix
val a = 0x_FF //~ K00014
val b = 0b_1 //~ K00014
val c = 0x_ //~ K00014
val d = 0b__ //~ K00014
