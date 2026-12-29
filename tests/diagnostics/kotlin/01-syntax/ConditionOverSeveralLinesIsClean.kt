//! expect: none
//! verdict: kotlinc 2.4.20 accept h=f1ea862007197584
// Inside the parentheses of a condition a line break ends nothing.
fun loops(a: Int, b: Int) {
    while (a
        + b > 0) println(a)
    while (a
        == 1) println(a)
    do println(b) while (a
        == b)
    for (i in a
        ..b) println(i)
}

fun branches(a: Int, b: Int): Int {
    if (a
        == 1) println(a)
    when (a
        + b) {
        1 -> println(b)
        else -> println(a)
    }
    // A `;` before `else` belongs to the `if`, also across a line break.
    val onOneLine = if (a > b) 1; else 2
    if (a > b) println(a);
    else println(b)
    when (a) {
        1 -> if (b > a) println(a); else -> println(b)
    }
    return onOneLine
}
