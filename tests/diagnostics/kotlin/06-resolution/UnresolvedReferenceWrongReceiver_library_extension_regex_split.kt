//! tests: K06011 library-extension-regex-split
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=2b676989373fa57d
fun splitByRegex() = "abc".split(Regex("b"))
