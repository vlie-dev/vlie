//! tests: K00031 missing-closing-backtick
//! verdict: kotlinc 2.4.20 reject h=630eb9d32847e54e SYNTAX@4:6 INT_LITERAL_WITH_LEADING_ZEROS@11:16
//! tests: K00031 continues-after-report
val `abc = 1
//~^ K02026
 // ^ K00031
// ^ K01009
  // ^^^ K01020
      // ^ K01020
        // ^ K01020
val recovery = 01 //~ K00035
