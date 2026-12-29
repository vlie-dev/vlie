//! tests: K27016 feature-enabled
//! language-version: 2.5
//! options: -Xcollection-literals
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=bdd36f506ab9ff04
annotation class Tags(val values: IntArray = [0])

@Tags([1, 2])
fun tagged() {}

fun values(): IntArray = [1, 2]
