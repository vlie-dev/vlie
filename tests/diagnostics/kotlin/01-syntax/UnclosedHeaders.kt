//! tests: K01001 code-after-the-fault
//! verdict: kotlinc 2.4.20 reject h=1972ebcb9282a136 SYNTAX@6:13 SYNTAX@7:5 SYNTAX@11:16 SYNTAX@12:5 SYNTAX@16:30 SYNTAX@21:19 SYNTAX@22:5 SYNTAX@26:13 SYNTAX@27:5
// A header with no `)` ends before a declaration on a line of its own, which is
// then the next statement and not the body.
fun ifHeader(flag: Boolean) {
    if (flag //~ K01001 unclosed-if
    val next = 1
    println(next)
}
fun whileHeader(flag: Boolean) {
    while (flag //~ K01001 unclosed-while
    val next = 1
    println(next)
}
fun doWhileHeader(flag: Boolean) {
    do println(1) while (flag //~ K01001 unclosed-do-while
    val next = 1
    println(next)
}
fun forHeader(list: List<Int>) {
    for (x in list //~ K01001 unclosed-for
    val next = 1
    println(next)
}
fun namedFunction(flag: Boolean) {
    if (flag //~ K01001 function-after-unclosed-if
    fun next() = 1
    println(next())
}
fun after() {}
