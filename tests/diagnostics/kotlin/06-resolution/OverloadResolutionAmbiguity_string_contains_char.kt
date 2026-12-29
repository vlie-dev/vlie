//! tests: K06008 string-contains-char
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=486fa5d46e9829dd
fun containsChar(): Boolean = "a".contains('b')
