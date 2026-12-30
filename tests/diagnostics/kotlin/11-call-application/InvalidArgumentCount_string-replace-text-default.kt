//! tests: K11002 string-replace-text-default
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=19b83a99edd96284
fun replaceText() = "a".replace("a", "b")
