//! verdict: kotlinc 2.4.20 reject h=6603a74bee492661 SYNTAX@2:11 INITIALIZER_TYPE_MISMATCH@5:26
package a.
//~^ K01015 trailing-dot

fun after() { val x: Int = "" }
//~^ K08001
