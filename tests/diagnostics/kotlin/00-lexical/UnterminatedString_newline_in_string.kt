//! verdict: kotlinc 2.4.20 reject h=eb4da0cadb5a221d SYNTAX@5:13 INT_LITERAL_WITH_LEADING_ZEROS@7:9 SYNTAX@8:16
//! tests: K00004 newline-in-string
//! tests: K00004 crlf-in-string
//! tests: K00004 continues-after-newline
val a = "bad
//          ^ K00004
val b = 01 //~ K00035
val crlf = "bad
//             ^ K00004
