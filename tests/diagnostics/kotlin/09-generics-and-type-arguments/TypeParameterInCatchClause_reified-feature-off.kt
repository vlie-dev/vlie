//! verdict: kotlinc 2.5.0 reject h=a18d3181ce146dd1 UNSUPPORTED_FEATURE@7:14
//! language-version: 2.5
//! options: -XXLanguage:-AllowReifiedTypeInCatchClause
//! tests: K09014 reified-feature-off
inline fun <reified T : Throwable> reified() {
    try {
    } catch (e: T) {
             // ^ K09014
    }
}
