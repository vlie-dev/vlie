//! verdict: kotlinc 2.4.20 accept h=474d46ec9a08d8d3 IMPOSSIBLE_IS_CHECK_WARNING@6:9 IMPOSSIBLE_IS_CHECK_WARNING@10:9
//! tests: K06001 cast-to-stdlib-type
//! expect: none
fun narrow(a: Any): Int {
    val s = a as String
    if (a is List<*>) {
        return 1
    }
    return when (a) {
        is Int -> a
        else -> 0
    }
}
