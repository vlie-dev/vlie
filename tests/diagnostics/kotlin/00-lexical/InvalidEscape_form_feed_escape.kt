//! tests: K00006 form-feed-escape
//! verdict: kotlinc 2.4.20 reject h=de6f23262f4ff24a ILLEGAL_ESCAPE@3:14
val text = "a\fb"
//           ^^ K00006
