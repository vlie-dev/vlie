//! tests: K29001 suppressed-by-detekt
//! options: -Wextra
//! verdict: kotlinc 2.4.20 accept h=c3f2a1a2c3a7ec4f UNUSED_VARIABLE@6:9 DIVISION_BY_ZERO@7:12 UNUSED_VARIABLE@12:9 DIVISION_BY_ZERO@13:12 UNUSED_VARIABLE@18:9 DIVISION_BY_ZERO@19:12 UNUSED_VARIABLE@24:9 DIVISION_BY_ZERO@25:12 UNUSED_VARIABLE@30:9 DIVISION_BY_ZERO@31:12 UNUSED_VARIABLE@36:9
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
