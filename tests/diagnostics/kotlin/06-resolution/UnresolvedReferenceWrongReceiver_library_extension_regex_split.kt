//! tests: K06011 library-extension-regex-split
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=2b676989373fa57d
fun splitByRegex() = "abc".split(Regex("b"))
