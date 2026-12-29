//! tests: K00006 unknown-string-escape
//! verdict: kotlinc 2.4.20 reject h=504e85709ad0f944 ILLEGAL_ESCAPE@4:14 INT_LITERAL_WITH_LEADING_ZEROS@6:16
//! tests: K00006 continues-after-report
val s = "bad \q escape"
          // ^^ K00006
val recovery = 01 //~ K00035
