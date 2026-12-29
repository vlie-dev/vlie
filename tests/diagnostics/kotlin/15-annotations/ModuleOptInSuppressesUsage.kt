//! verdict: kotlinc 2.4.20 reject h=1d2176eec88c4ede OPT_IN_USAGE_ERROR@38:5 OPT_IN_USAGE_ERROR@40:5
//! options: -opt-in=sample.Accepted,sample.Outer.Nested
//! tests: K15001 module-opt-in
//! tests: K15001 module-opt-in-other-marker
// The module's `-opt-in` option accepts the markers it names by their class
// names, and no other one.
package sample

@RequiresOptIn
annotation class Accepted

@RequiresOptIn
annotation class Other

@RequiresOptIn
annotation class Nested

class Outer {
    @RequiresOptIn
    annotation class Nested
}

@Accepted
fun accepted() {}

@Outer.Nested
fun nested() {}

@Other
fun other() {}

@Nested
fun sameName() {}

fun use() {
    accepted()
    nested()
    other()
 // ^^^^^ K15001 module-opt-in-other-marker
    sameName()
 // ^^^^^^^^ K15001 module-opt-in-other-marker
}
