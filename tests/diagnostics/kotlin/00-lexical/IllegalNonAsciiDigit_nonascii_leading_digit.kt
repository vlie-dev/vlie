//! tests: K00003 nonascii-leading-digit
//! verdict: kotlinc 2.4.20 reject h=610309fdbbaadfd7 MUST_BE_INITIALIZED@4:1 SYNTAX@4:8 SYNTAX@4:9 INT_LITERAL_WITH_LEADING_ZEROS@8:16
//! tests: K00003 continues-after-report
val x = ٠123
     // ^ K00003
     // ^ K01022
      // ^^^ K01020
val recovery = 01 //~ K00035
