//! verdict: kotlinc 2.4.20 reject h=591ee41f17280a83 MUST_BE_INITIALIZED@4:1 SYNTAX@4:8 SYNTAX@4:9 INT_LITERAL_WITH_LEADING_ZEROS@8:16
//! tests: K00001 unexpected-character
//! tests: K00001 continues-after-error
val x = §
     // ^ K00001 unexpected-character
     // ^ K01022
val y = 42
val recovery = 01 //~ K00035
