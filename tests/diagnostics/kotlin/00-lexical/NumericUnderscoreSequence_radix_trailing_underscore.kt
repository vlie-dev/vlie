//! verdict: kotlinc 2.4.20 reject h=e028a8c4237da74b ILLEGAL_UNDERSCORE@3:9 ILLEGAL_UNDERSCORE@4:9
//! tests: K00014 radix-trailing-underscore
val a = 0xFF_ //~ K00014
val b = 0b1_ //~ K00014
