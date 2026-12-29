//! verdict: kotlinc 2.4.20 accept h=daa0f044cfddb1f9
//! tests: K00014 interior-underscores
//! tests: K00014 unsigned-suffix-boundary
//! expect: none
val a = 1__2
val b = 0xA_B
val c = 0b1_0
val d = 1_u
val e = 1_uL
