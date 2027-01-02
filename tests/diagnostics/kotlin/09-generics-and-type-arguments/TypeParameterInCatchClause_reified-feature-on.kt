//! verdict: kotlinc 2.5.0 reject h=044f1a6540feed02 TYPE_PARAMETER_IN_CATCH_CLAUSE@13:14
//! language-version: 2.3
//! options: -XXLanguage:+AllowReifiedTypeInCatchClause
//! tests: K09014 reified-feature-on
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
