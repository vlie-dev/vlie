//! tests: K00009 line-feed-character
//! verdict: kotlinc 2.4.20 reject h=e60ea07811c9a735 INCORRECT_CHARACTER_LITERAL@5:9 SYNTAX@6:1 INT_LITERAL_WITH_LEADING_ZEROS@7:16
//! tests: K00009 continues-after-report
//! at: K00009@5:9
val c = '
'
val recovery = 01 //~ K00035
