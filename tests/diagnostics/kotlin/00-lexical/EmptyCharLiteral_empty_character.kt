//! tests: K00008 empty-character
//! verdict: kotlinc 2.4.20 reject h=abc5113ab36f106a EMPTY_CHARACTER_LITERAL@4:9 INT_LITERAL_WITH_LEADING_ZEROS@6:16
//! tests: K00008 continues-after-report
val c = ''
     // ^^ K00008
val recovery = 01 //~ K00035
