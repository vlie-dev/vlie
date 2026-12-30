//! verdict: kotlinc 2.5.0 reject h=7b0c08ef9aa7f8c4 UNRESOLVED_REFERENCE@3:12 UNRESOLVED_REFERENCE@5:12
fun missing() {
    kotlin.absent
//         ^ K06004 absent-package-member
    kotlin.absent.name
//         ^ K06004 absent-package-segment
}
