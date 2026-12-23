//! expect: none
//! verdict: kotlinc 2.4.20 accept h=a049bf7df4ea55b2
operator fun String.get(row: Int, column: Int): Char = this[row + column]

fun trailingComma(text: String): Char = text[
    0,
    1,
]

fun parenthesizedSelector(text: String?, length: String.() -> Int): Int? = text?.(length)()
