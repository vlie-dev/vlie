//! tests: K00026 extra-digit-in-character-literal
//! verdict: kotlinc 2.4.20 reject h=4305f6f6b1905477 ILLEGAL_ESCAPE@4:9 INT_LITERAL_WITH_LEADING_ZEROS@5:16
//! tests: K00026 continues-after-report
val c = '\u0041F' //~ K00026 extra-digit-in-character-literal
val recovery = 01 //~ K00035
