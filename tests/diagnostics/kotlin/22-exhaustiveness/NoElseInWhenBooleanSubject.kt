//! verdict: kotlinc 2.4.20 reject h=1cdf5b2366bc1b67 NO_ELSE_IN_WHEN@8:42 NO_ELSE_IN_WHEN@13:46 NO_ELSE_IN_WHEN@18:46 NO_ELSE_IN_WHEN@24:18 NO_ELSE_IN_WHEN@31:18
//! from: compiler/testData/diagnostics/tests/when/exhaustiveBooleanWhenWithUntrivialConst.kt
const val YES = true
const val NO = false
const val LEFT = "left"
const val RIGHT = "right"

fun comparisons(flag: Boolean): String = when (flag) { //~ K22006 non-constant-conditions
    (2 == 2) -> "yes"
    (2 == 1) -> "no"
}

fun constantForTrue(flag: Boolean): String = when (flag) { //~ K22006 const-val-is-not-a-literal
    YES -> "yes"
    false -> "no"
}

fun comparedStrings(flag: Boolean): String = when (flag) { //~ K22006 one-literal-branch
    true -> "yes"
    (LEFT == RIGHT) -> "no"
}

fun constantsOnly(flag: Boolean) {
    val result = when (flag) { //~ K22006 const-vals-only
        YES -> 1
        NO -> 2
    }
}

fun repeatedConstant(flag: Boolean) {
    val result = when (flag) { //~ K22006 repeated-const-val
        YES -> 1
        YES -> 2
        false -> 3
    }
}
