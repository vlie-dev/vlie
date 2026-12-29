//! tests: K06004 library-type-alias-unknown-member
//! verdict: kotlinc 2.4.20 reject h=f50ebbd8ed6e3465 UNRESOLVED_REFERENCE@5:40
package p

fun use(l: ArrayList<String>): Int = l.missing()
//                                   ^ K06004 unresolved-member
