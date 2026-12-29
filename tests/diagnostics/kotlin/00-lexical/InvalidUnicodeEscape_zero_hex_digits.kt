//! tests: K00007 zero-hex-digits
//! verdict: kotlinc 2.4.20 reject h=741123e8f1ce42ec ILLEGAL_ESCAPE@4:10 INT_LITERAL_WITH_LEADING_ZEROS@6:16
//! tests: K00007 continues-after-report
val s = "\uZ"
      // ^^ K00007
val recovery = 01 //~ K00035
