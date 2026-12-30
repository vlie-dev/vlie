//! options: -Xcontext-sensitive-resolution
//! verdict: kotlinc 2.4.20 reject h=01c9008e97ddb6da OVERLOAD_RESOLUTION_AMBIGUITY@23:32 OVERLOAD_RESOLUTION_AMBIGUITY@24:34 OVERLOAD_RESOLUTION_AMBIGUITY@26:8
// The type of a tested value gives a name to no class where the name is
// ambiguous, only where nothing has it.
// ===== file: a.kt =====
package a

class Shared
// ===== file: b.kt =====
package b

class Shared
// ===== file: main.kt =====
package app

import a.*
import b.*

sealed interface Root {
    class Shared : Root
}

fun any(value: Any) = value is Shared //~ K06008 star-imported-tested-type
fun root(value: Root) = value is Shared //~ K06008 star-imported-tested-type
fun branch(value: Root) = when (value) {
    is Shared -> 1 //~ K06008 star-imported-tested-type
    else -> 2
}
