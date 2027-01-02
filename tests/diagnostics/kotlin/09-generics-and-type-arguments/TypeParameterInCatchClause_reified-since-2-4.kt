//! verdict: kotlinc 2.5.0 reject h=5f366e6e7bf29590 TYPE_PARAMETER_IN_CATCH_CLAUSE@12:14
//! language-version: 2.4
//! tests: K09014 reified-since-2-4
inline fun <reified T : Throwable> reified() {
    try {
    } catch (e: T) {
    }
}

fun <T : Throwable> plain() {
    try {
    } catch (e: T) {
             // ^ K09014
    }
}
