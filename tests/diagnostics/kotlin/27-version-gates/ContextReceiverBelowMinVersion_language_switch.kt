//! tests: K27006 language-switch
//! language-version: 2.1
//! options: -XXLanguage:+ContextParameters
//! expect: none
//! verdict: kotlinc 2.4.21 accept h=617ddad3650febc0
context(value: String)
fun consume() {}
