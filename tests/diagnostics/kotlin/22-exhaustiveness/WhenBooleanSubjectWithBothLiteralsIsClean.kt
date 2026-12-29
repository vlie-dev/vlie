//! verdict: kotlinc 2.4.20 accept h=c76247dcdc57dd2a
//! tests: K22006 both-boolean-literals
//! expect: none
const val YES = true
const val NO = false

fun literals(flag: Boolean): String = when (flag) {
    true -> "yes"
    false -> "no"
}

fun literalsAfterConstants(flag: Boolean) {
    val result = when (flag) {
        YES -> 1
        NO -> 2
        true -> 3
        false -> 4
    }
}

fun comparisonsWithElse(flag: Boolean): String = when (flag) {
    (2 == 2) -> "yes"
    else -> "no"
}
