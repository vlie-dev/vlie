//! tests: K00024 hex-string-escape
//! verdict: kotlinc 2.4.20 reject h=c2df1fdb0bca4606 ILLEGAL_ESCAPE@4:14 INT_LITERAL_WITH_LEADING_ZEROS@6:16
//! tests: K00024 continues-after-report
val s = "hex \x41 escape"
          // ^^^^ K00024
val recovery = 01 //~ K00035
