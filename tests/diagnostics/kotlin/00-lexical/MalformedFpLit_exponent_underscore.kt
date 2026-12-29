//! verdict: kotlinc 2.4.20 reject h=3d155be66f4c7a9d ILLEGAL_UNDERSCORE@3:9 ILLEGAL_UNDERSCORE@4:9
//! tests: K00017 exponent-underscore
val a = 1e_5 //~ K00017
val b = 1e5_ //~ K00017
