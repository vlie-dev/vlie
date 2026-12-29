//! verdict: kotlinc 2.4.20 reject h=6afb032e86609128 UNRESOLVED_REFERENCE@6:23 UNRESOLVED_REFERENCE@10:28 UNRESOLVED_REFERENCE@16:28
//! tests: K06004 missing-callable-reference
//! tests: K06004 missing-qualified-callable-reference
//! tests: K06012 unknown-constructor
fun broken() {
    val reference = ::Missing //~ K06004
}

fun qualified(value: String) {
    val reference = value::absent //~ K06004
}

class Present

fun sourceQualified(value: Present) {
    val reference = value::absent //~ K06004 missing-source-class-callable-reference
}
