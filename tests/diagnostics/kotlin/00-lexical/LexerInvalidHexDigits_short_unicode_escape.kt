//! tests: K00027 short-unicode-escape
//! verdict: kotlinc 2.4.20 reject h=9bd1dfedeb1c3f1f ILLEGAL_ESCAPE@4:14 INT_LITERAL_WITH_LEADING_ZEROS@6:16
//! tests: K00027 continues-after-report
val s = "bad \u12 escape"
          // ^^^^ K00027
val recovery = 01 //~ K00035
