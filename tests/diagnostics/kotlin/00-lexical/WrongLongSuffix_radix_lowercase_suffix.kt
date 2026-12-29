//! verdict: kotlinc 2.4.20 reject h=a0b88ecee8a7d47e WRONG_LONG_SUFFIX@3:12 WRONG_LONG_SUFFIX@4:13
//! tests: K00034 radix-lowercase-suffix
val a = 0xAl //~ K00034
val b = 0b1ul //~ K00034
