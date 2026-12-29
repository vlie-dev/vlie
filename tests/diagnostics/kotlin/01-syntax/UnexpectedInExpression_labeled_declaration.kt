//! verdict: kotlinc 2.4.20 reject h=e74cb115dbef975e SYNTAX@5:10
// A label takes an expression. A declaration on the next line isn't one, and
// is read as the declaration it is.
fun labeled() {
    here@
    val x = 1 //~ K01022 labeled-declaration
    use(x)
}

fun use(x: Int) {}
