//! verdict: kotlinc 2.4.20 reject h=34f9cd7cb10cd0aa SYNTAX@3:16 SYNTAX@3:17 INCORRECT_CHARACTER_LITERAL@6:17
//! tests: K00006 before-line-end
val text = "abc\
            // ^ K00006 before-line-end
             // ^ K00004
val character = '\
             // ^ K00004
val after = 1
