//! tests: K11002 string-replace-explicit
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=05e42dbd1f4b3bd5
fun replaceExplicit() = "a".replace("a", "b", false)
