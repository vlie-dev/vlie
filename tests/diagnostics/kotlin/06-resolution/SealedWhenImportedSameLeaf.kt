//! expect: none
// ===== file: p/Hierarchy.kt =====
// MODULE: lib ->
package p

sealed interface Root {
    sealed interface Middle : Root {
        object Leaf : Middle
    }
}

// ===== file: app/Use.kt =====
// MODULE: app -> lib
package app

import p.Root
import p.Root.Middle.Leaf

fun choose(root: Root): Int = when (root) {
    Leaf -> 1
    else -> 0
}
