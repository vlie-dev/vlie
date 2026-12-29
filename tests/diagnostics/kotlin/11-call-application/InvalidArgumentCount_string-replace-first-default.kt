//! tests: K11002 string-replace-first-default
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=cef9ab385b8a5197
fun replaceFirstText() = "a".replaceFirst("a", "b")
