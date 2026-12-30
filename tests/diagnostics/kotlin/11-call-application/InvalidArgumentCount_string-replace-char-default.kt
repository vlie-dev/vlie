//! tests: K11002 string-replace-char-default
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=5af15e01d995b203
fun replaceChar() = "a".replace('a', 'b')
