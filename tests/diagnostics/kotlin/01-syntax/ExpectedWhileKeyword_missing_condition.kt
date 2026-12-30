//! verdict: kotlinc 2.4.20 reject h=ff8baa57b6952db3 SYNTAX@4:18
// The statement after a `do` body with no `while` is read as itself.
fun doLoop(x: Int) {
    do { use(x) } //~ K01011 missing-condition
    use(x)
}

fun use(x: Int) {}
