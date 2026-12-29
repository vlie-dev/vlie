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
