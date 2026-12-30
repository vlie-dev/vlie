//! verdict: kotlinc 2.4.20 reject h=f437c4254da09eb0 UNRESOLVED_REFERENCE@8:18 UNRESOLVED_REFERENCE@10:27 RECURSIVE_TYPEALIAS_EXPANSION@11:19 RECURSIVE_TYPEALIAS_EXPANSION@12:20 RECURSIVE_TYPEALIAS_EXPANSION@15:22 RECURSIVE_TYPEALIAS_EXPANSION@16:23 RECURSIVE_TYPEALIAS_EXPANSION@34:22 RECURSIVE_TYPEALIAS_EXPANSION@35:23 UNRESOLVED_REFERENCE@42:22
//! tests: K06001 failed-alias-in-use
// What keeps an alias from standing for a type is reported where the alias is
// written, and not where the alias is used, by another alias included.
// ===== file: aliases.kt =====
package aliases

typealias Gone = Missing
typealias Throughout = Gone
typealias Elements = List<Missing>
typealias First = Second
typealias Second = First

class Members {
    typealias Left = Right
    typealias Right = Left
}
// ===== file: main.kt =====
package app

import aliases.*

typealias Again = First

fun gone(value: Gone, through: Throughout, elements: Elements) {}
fun cyclic(value: First, again: Again) {}
fun member(value: Members.Left) {}
fun <T : Gone> bound(value: T) {}
fun tested(value: Any): Boolean = value is Gone

class Child : Gone()

class Host {
    typealias Left = Right //~ K06001 cyclic-type-aliases
    typealias Right = Left //~ K06001 cyclic-type-aliases
    typealias Outside = Left

    val left: Left? = null
    val outside: Outside? = null
}

fun unrelated(value: Missing) {} //~ K06001 type
