//! tests: K00010 surrogate-code-unit
//! tests: K00027 four-hex-digits
//! tests: K00026 exact-character-escape
//! verdict: kotlinc 2.4.20 accept h=035a4f0934bb824e
//! tests: K00007 four-hex-digits
//! expect: none
val codeUnits = "\uD800-\uDFFF"
val lowSurrogate = '\uDC00'
