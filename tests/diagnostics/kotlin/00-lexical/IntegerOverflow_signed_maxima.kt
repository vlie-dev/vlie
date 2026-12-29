//! verdict: kotlinc 2.4.20 accept h=ab9af3bdacac0d97
//! tests: K00016 signed-maxima
//! tests: K00016 signed-max
//! tests: K00016 signed-promotion
//! expect: none
val a = 9223372036854775807L
val b = 0b111111111111111111111111111111111111111111111111111111111111111L
val c = 0x7FFFFFFFFFFFFFFF
val promoted = 2147483648
val plain = 9223372036854775807
