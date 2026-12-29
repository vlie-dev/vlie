//! verdict: kotlinc 2.4.20 reject h=b7708bfb622c9b4a INCORRECT_CHARACTER_LITERAL@4:9 INT_LITERAL_WITH_LEADING_ZEROS@6:9 INCORRECT_CHARACTER_LITERAL@7:13
//! tests: K00004 character-before-newline
//! tests: K00004 empty-character-before-newline
val a = 'a
     // ^^ K00004
val b = 01 //~ K00035
val empty = '
//          ^ K00004
