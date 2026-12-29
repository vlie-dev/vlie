//! expect: none
//! tests: K01022 missing-operand
//! tests: K01022 labeled-declaration
//! tests: K01022 empty-initializer
//! tests: K01039 missing-branch
//! tests: K01040 missing-body
//! tests: K01041 missing-body
//! tests: K01048 arguments-without-comma
//! verdict: kotlinc 2.4.20 accept h=a6ecfd8d6e86a4d1
// Every position holds its expression, some of them on the next line.
class Spread(vararg val x: Int)

fun spreads(xs: IntArray) {
    use(*xs)
    use(1, *xs, 2)
    Spread(*xs)
}

fun use(vararg x: Int) {}

fun labels(xs: List<Int>) {
    here@ for (x in xs) {
        if (x > 1) continue@here
    }
    there@
    while (xs.isEmpty()) break@there
}

fun bodies(x: Boolean, xs: List<Int>): Int {
    if (x)
        use(1)
    else
        use(2)
    for (y in xs)
        use(y)
    while (x)
        return 1
    do use(3) while (x)
    val value =
        if (x) 1 else 2
    val function =
        fun(y: Int): Int = y
    return function(
        value,
    )
}
