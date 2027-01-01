//! enable: K20003
//! verdict: kotlinc 2.5.0 accept h=9594d142c444fa39
fun both(flag: Boolean): Int {
    if (flag) {
        TODO()
    } else {
        error("no")
    }
    val after = 1 //~ K20003
}

fun one(flag: Boolean): Int {
    if (flag) TODO()
    return 1
}
