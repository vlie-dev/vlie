//! tests: K00016 unsigned-promotion
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=0ce766f687fbaf64
val small = 42u
val promoted: ULong = 4294967296u
val widest = 18446744073709551615u
val hex = 0xFFFF_FFFF_FFFF_FFFFuL
