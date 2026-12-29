//! tests: K00033 closing-backtick-after-newline
//! verdict: kotlinc 2.4.20 reject h=f4ae2543fbda88b9 MUST_BE_INITIALIZED@5:1 SYNTAX@5:6 SYNTAX@10:1 SYNTAX@10:11 SYNTAX@10:13 SYNTAX@10:15 INT_LITERAL_WITH_LEADING_ZEROS@16:16
//! tests: K00033 continues-after-report
//! tests: K00031 missing-backtick-after-newline
val `my
//~^ K02026
 // ^ K00033
// ^ K01009
  // ^^ K01020
identifier` = 1
//~^ K01020
       // ^ K00031
       // ^ K01020
         // ^ K01020
           // ^ K01020
val recovery = 01 //~ K00035
