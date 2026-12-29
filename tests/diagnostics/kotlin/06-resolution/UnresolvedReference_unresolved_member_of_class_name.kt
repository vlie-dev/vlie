//! verdict: kotlinc 2.4.20 reject h=6c86e374a59f9bcb UNRESOLVED_REFERENCE@5:30
//! tests: K06004 unresolved-member-of-class-name
class Registry

fun lookup(): Int = Registry.entries
                 // ^^^^^^^^^^^^^^^^ K06004
