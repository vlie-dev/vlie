//! tests: K06008 string-contains-regex
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=feeb8bac3fe9bf26
fun containsRegex(): Boolean = "a".contains(Regex("b"))
