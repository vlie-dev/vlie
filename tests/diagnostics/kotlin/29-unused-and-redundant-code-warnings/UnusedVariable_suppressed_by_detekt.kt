//! tests: K29001 suppressed-by-detekt
//! options: -Wextra
@Suppress("UnusedVariable")
fun byBare(x: Int): Int {
    val unused = 1
    return x / 0 //~ K32001
}

@Suppress("unused")
fun byDetektAlias(x: Int): Int {
    val unused = 2
    return x / 0 //~ K32001
}

@Suppress("detekt:UnusedVariable")
fun byColon(x: Int): Int {
    val unused = 3
    return x / 0 //~ K32001
}

@Suppress("detekt.UnusedVariable")
fun byDot(x: Int): Int {
    val unused = 4
    return x / 0 //~ K32001
}

@Suppress("detekt:style:UnusedVariable")
fun byRuleset(x: Int): Int {
    val unused = 5
    return x / 0 //~ K32001
}

@Suppress("detekt:invented:UnusedVariable")
fun byInventedRuleset(): Int {
    val unused = 6
    //  ^^^^^^ K29001
    return 1
}
