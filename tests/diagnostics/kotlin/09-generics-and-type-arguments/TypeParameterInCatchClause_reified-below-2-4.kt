//! verdict: kotlinc 2.5.0 reject h=533b29fad32b232c UNSUPPORTED_FEATURE@6:14
//! language-version: 2.3
//! tests: K09014 reified-below-2-4
inline fun <reified T : Throwable> reified() {
    try {
    } catch (e: T) {
             // ^ K09014
    }
}
