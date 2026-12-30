//! tests: K27016 annotation-literal
//! language-version: 2.5
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=93c9a6a31bf5f8d7
annotation class Tags(val values: IntArray = [0])
@Tags([1, 2]) fun tagged() {}
