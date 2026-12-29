//! tests: K00010 supplementary-character
//! verdict: kotlinc 2.4.20 reject h=cee2222d0e85ff01 TOO_MANY_CHARACTERS_IN_CHARACTER_LITERAL@4:9 INT_LITERAL_WITH_LEADING_ZEROS@6:16
//! tests: K00010 continues-after-report
val c = '😀'
     // ^^^ K00010
val recovery = 01 //~ K00035
