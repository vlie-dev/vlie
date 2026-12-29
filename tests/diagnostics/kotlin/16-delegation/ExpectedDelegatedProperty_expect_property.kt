//! verdict: kotlinc 2.4.20 reject h=57a710154e04b50b NOT_A_MULTIPLATFORM_COMPILATION@4:1 DELEGATE_SPECIAL_FUNCTION_MISSING@4:23 EXPECTED_DELEGATED_PROPERTY@4:26
//! tests: K16009 expect-property
class Cell

expect val value: Int by Cell() //~ K16006
                   // ^^^^^^^^^ K16009
