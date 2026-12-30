//! verdict: kotlinc 2.4.20 accept h=5047d252747d2d11 REDUNDANT_ELSE_IN_WHEN@24:5
//! options: -Xcontext-sensitive-resolution
//! tests: K06016 sealed-when-imported-same-leaf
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
