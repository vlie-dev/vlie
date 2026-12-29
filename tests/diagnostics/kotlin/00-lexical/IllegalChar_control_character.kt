//! tests: K00002 control-character
//! verdict: kotlinc 2.4.20 reject h=cbd13871927c753e MUST_BE_INITIALIZED@4:1 SYNTAX@4:8 SYNTAX@4:9 INT_LITERAL_WITH_LEADING_ZEROS@8:16
//! tests: K00002 continues-after-report
val x =  y
     // ^ K00002
     // ^ K01022
       // ^ K01020
val recovery = 01 //~ K00035
