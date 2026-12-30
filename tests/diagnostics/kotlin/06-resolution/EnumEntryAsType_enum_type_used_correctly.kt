//! verdict: kotlinc 2.4.20 accept h=8e82b4b3c57e436e
//! tests: K06003 enum-type-used-correctly
//! expect: none
enum class Color { RED, GREEN }

fun paint(c: Color): Color = c
