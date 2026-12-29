//! tests: K27016 annotation-literal
//! language-version: 2.5
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=016403aa8b7932d6
annotation class Tags(val values: IntArray = [0])
@Tags([1, 2]) fun tagged() {}
