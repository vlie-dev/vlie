//! verdict: kotlinc 2.5.0 reject h=3a7cda198f890916 UNRESOLVED_REFERENCE@3:23 UNRESOLVED_REFERENCE@8:23 UNRESOLVED_REFERENCE@13:23
fun safeAccess() {
    kotlin.coroutines.absent?.toString()
//                    ^ K06004 absent-package-member
}

fun reference() {
    kotlin.coroutines.absent::toString
//                    ^ K06004 absent-package-member
}

fun indexed() {
    kotlin.coroutines.absent[0, 1]
//                    ^ K06004 absent-package-member
}
