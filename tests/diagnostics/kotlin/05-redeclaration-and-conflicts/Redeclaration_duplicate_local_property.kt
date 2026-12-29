//! options: -Xreturn-value-checker=full
//! verdict: kotlinc 2.4.20 reject h=9aa3b37efb970d93 REDECLARATION@6:9 REDECLARATION@8:9 REDECLARATION@13:9 REDECLARATION@15:9 REDECLARATION@20:9 REDECLARATION@22:9
// Named locals conflict. Backticks don't change a name, and `_` in them
// is a name.
fun named(it: Iterator<Int>) {
    val item = it.next()
//      ^^^^ K05001 duplicate-local-property
    val item = it.next()
//      ^^^^ K05001 duplicate-local-property
}

fun quoted(it: Iterator<Int>) {
    val other = it.next()
//      ^^^^^ K05001 duplicate-local-property
    val `other` = it.next()
//      ^^^^^^^ K05001 duplicate-local-property
}

fun underscore(it: Iterator<Int>) {
    val `_` = it.next()
//      ^^^ K05001 duplicate-local-property
    val `_` = it.next()
//      ^^^ K05001 duplicate-local-property
}
