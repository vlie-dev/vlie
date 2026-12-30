//! verdict: kotlinc 2.4.20 reject h=0908fb42e20967ce UNRESOLVED_REFERENCE@5:24
//! tests: K06004 unresolved-member-access
class Box

fun f(b: Box): Int = b.missing
                  // ^^^^^^^^^ K06004
