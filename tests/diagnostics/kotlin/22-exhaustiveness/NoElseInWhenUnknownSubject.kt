//! verdict: kotlinc 2.4.20 reject h=e76230da9304c028 UNRESOLVED_REFERENCE@7:25 UNRESOLVED_REFERENCE@11:23 NO_ELSE_IN_WHEN@12:13 NO_ELSE_IN_WHEN@17:27 UNRESOLVED_REFERENCE@18:8 UNRESOLVED_REFERENCE@22:7 NO_ELSE_IN_WHEN@26:19
//! tests: K22006 unresolved-types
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

fun after(e: E) = when (e) { //~ K22006 report-after-unknown
    E.A -> 1
}
