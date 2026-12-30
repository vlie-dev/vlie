//! verdict: kotlinc 2.5.0 reject h=29bbdc94bdb80c8b INT_LITERAL_OUT_OF_RANGE@5:9 LEADING_WHITESPACE_REQUIRED@5:11 UNRESOLVED_REFERENCE@5:11 SYNTAX@5:12 INT_LITERAL_OUT_OF_RANGE@8:9 LEADING_WHITESPACE_REQUIRED@8:11 UNRESOLVED_REFERENCE@8:11 SYNTAX@8:14 INT_LITERAL_OUT_OF_RANGE@11:9
//! tests: K00011 binary-prefix-before-letter
//! tests: K00011 binary-prefix-before-f
//! tests: K00011 bare-binary-prefix
val a = 0bz
     // ^^ K00011 binary-prefix-before-letter
       // ^ K01020
val b = 0Bfoo
     // ^^ K00011 binary-prefix-before-f
       // ^^^ K01020
val c = 0b
     // ^^ K00011 bare-binary-prefix
