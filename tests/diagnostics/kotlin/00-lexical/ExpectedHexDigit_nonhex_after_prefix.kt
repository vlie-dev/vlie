//! tests: K00012 nonhex-after-prefix
//! verdict: kotlinc 2.5.0 reject h=db51a00baa8f874d INT_LITERAL_OUT_OF_RANGE@4:9 LEADING_WHITESPACE_REQUIRED@4:11 UNRESOLVED_REFERENCE@4:11 SYNTAX@4:14 INT_LITERAL_WITH_LEADING_ZEROS@7:16
//! tests: K00012 continues-after-report
val x = 0xGHI
     // ^^ K00012
       // ^^^ K01020
val recovery = 01 //~ K00035
