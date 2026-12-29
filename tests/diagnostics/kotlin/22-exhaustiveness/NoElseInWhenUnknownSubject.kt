//! verdict: kotlinc 2.4.20 reject h=f8c0ef61737516c7 UNRESOLVED_REFERENCE@6:25 UNRESOLVED_REFERENCE@10:23 NO_ELSE_IN_WHEN@11:13 NO_ELSE_IN_WHEN@16:27 UNRESOLVED_REFERENCE@17:8 UNRESOLVED_REFERENCE@21:7 NO_ELSE_IN_WHEN@25:19
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
sealed class Shape
class Dot : Shape()
class Broken : Shape(), Unresolved //~ K06001

enum class E { A, B }

fun unknownSubject(x: Missing) { //~ K06001
    val a = when (x) {
        E.A -> 1
    }
}

fun unknownType(x: Any) = when (x) {
    is Other -> 1 //~ K06001
}

fun unreadableEntry(x: E) = when (x) {
    E.C -> 1 //~ K06004
    else -> 2
}

fun after(e: E) = when (e) { //~ K22006
    E.A -> 1
}
