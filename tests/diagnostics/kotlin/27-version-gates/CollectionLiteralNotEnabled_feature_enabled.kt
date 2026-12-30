//! tests: K27016 feature-enabled
//! language-version: 2.5
//! options: -Xcollection-literals
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=4d8088442c87d5bf
annotation class Tags(val values: IntArray = [0])

@Tags([1, 2])
fun tagged() {}

fun values(): IntArray = [1, 2]
