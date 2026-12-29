//! verdict: kotlinc 2.4.20 reject h=7d51422e3eb31575 ILLEGAL_UNDERSCORE@3:9
//! tests: K00014 decimal-underscore-before-long
val a = 1_L //~ K00014
