//! verdict: kotlinc 2.4.20 accept h=809039a7c14c5295
//! tests: K00018 infinity
//! expect: none
val doubleOverflow = 1e1000
val floatOverflow = 3.5e38f
val uppercaseFloatOverflow = 3.5e38F
val negativeFloatOverflow = -3.5e38F
