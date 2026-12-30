//! verdict: kotlinc 2.4.20 reject h=a4506fed3f49af87 CATCH_PARAMETER_WITH_DEFAULT_VALUE@4:14
fun f() {
    try {
    } catch (e: Exception = Exception()) { //~ K02005 default-value
    }
}
