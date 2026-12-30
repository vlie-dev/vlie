//! verdict: kotlinc 2.5.0 reject h=a4636ce13280943a CATCH_PARAMETER_WITH_DEFAULT_VALUE@4:14
fun f(): Int {
    try {
    } catch (e: Exception = Exception()) { //~ K02005 continues-after-default
    }
    return 1
}
