//! verdict: kotlinc 2.4.20 accept h=ca0099c315a2781b
//! tests: K00026 paired-surrogate-escapes
//! tests: K00007 four-hex-digits
//! tests: K00027 four-hex-digits
//! expect: none
val emoji = "\uD83C\uDF09F"
val withHexDigit = "\u0041F"
