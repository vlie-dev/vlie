//! tests: K27006 language-switch
//! language-version: 2.1
//! options: -XXLanguage:+ContextParameters
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=9b40517d040eda62
context(value: String)
fun consume() {}
