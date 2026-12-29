//! verdict: kotlinc 2.4.20 reject h=73de7a91592f6ce1 MUST_BE_INITIALIZED@5:1 SYNTAX@5:6 SYNTAX@9:1 SYNTAX@9:11 SYNTAX@9:13 SYNTAX@9:15 INT_LITERAL_WITH_LEADING_ZEROS@15:16
//! tests: K00033 closing-backtick-after-newline
//! tests: K00033 continues-after-report
//! tests: K00031 missing-backtick-after-newline
val `my
//~^ K02026
 // ^ K00033
  // ^^ K01009
identifier` = 1
//~^ K01020
       // ^ K00031
       // ^ K01020
         // ^ K01020
           // ^ K01020
val recovery = 01 //~ K00035
