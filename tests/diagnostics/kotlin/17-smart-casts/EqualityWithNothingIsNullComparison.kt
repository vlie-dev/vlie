//! expect: none
//! verdict: kotlinc 2.5.0 accept h=2da098875d8d6f50 RETURN_VALUE_NOT_USED@7:7 RETURN_VALUE_NOT_USED@10:19 RETURN_VALUE_NOT_USED@15:18 RETURN_VALUE_NOT_USED@19:27 RETURN_VALUE_NOT_USED@24:19 RETURN_VALUE_NOT_USED@30:19
// A value of the type `Nothing?` is `null`, so a comparison with one tells what
// a comparison with the literal does.
fun equal(s: String?, n: Nothing?) {
    if (s == n) return
    s.length
}
fun unequal(s: String?, n: Nothing?) {
    if (s != n) s.length
}
fun value(value: Any) {}
fun identity(s: Any?, n: Nothing?) {
    if (n === s) return
    s.hashCode().toLong()
    value(s)
}
fun safeCall(s: String?, n: Nothing?) {
    if (s?.length != n) s.length
}
fun branches(s: String?, n: Nothing?) {
    when (s) {
        n -> {}
        else -> s.length
    }
}
fun subject(s: String?, n: Nothing?) {
    when (n) {
        s -> {}
        else -> s.length
    }
}
fun covered(b: Boolean?, n: Nothing?): Int = when (b) {
    true -> 1
    false -> 2
    n -> 3
}
