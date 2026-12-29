//! verdict: kotlinc 2.4.20 accept h=de371d6de9a16cae
//! tests: K00019 rounded-zero
//! expect: none
val doubleUnderflow = 1e-325
val floatUnderflow = 1e-50f
val negativeFloatUnderflow = -1e-50F
