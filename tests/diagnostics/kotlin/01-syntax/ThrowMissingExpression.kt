//! verdict: kotlinc 2.4.20 reject h=29e9ce9ef9db8e12 TYPE_MISMATCH@3:5 SYNTAX@3:10 TYPE_MISMATCH@8:5 SYNTAX@8:10 TYPE_MISMATCH@15:15 SYNTAX@15:20
fun emptyThrowAtBrace() {
    throw
}
//~^ K01068 missing-expression-at-brace

fun emptyThrowBeforeDeclaration() {
    throw
    val x = 1
    //~^ K01068 missing-expression-before-val
    check(x == 1)
}

fun emptyThrowBeforeElse(flag: Boolean): Int =
    if (flag) throw
    else 1
    //~^ K01068 missing-expression-before-else
