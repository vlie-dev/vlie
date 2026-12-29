//! verdict: kotlinc 2.4.20 accept h=be990bff3399ef86
//! tests: K00001 unicode-letter
//! expect: none
//! varies: an Arabic letter with a digit, and a letter outside the BMP
val ʰa٤ = 1
val 𐐀_1 = 2
