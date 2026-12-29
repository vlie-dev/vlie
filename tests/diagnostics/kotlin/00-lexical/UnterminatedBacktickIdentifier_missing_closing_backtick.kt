//! verdict: kotlinc 2.4.20 reject h=9f5c13cd2b5b8ddb SYNTAX@4:6 INT_LITERAL_WITH_LEADING_ZEROS@7:16
//! tests: K00031 missing-closing-backtick
//! tests: K00031 continues-after-report
val `abc = 1
 // ^ K00031
  // ^^^ K01009
val recovery = 01 //~ K00035
