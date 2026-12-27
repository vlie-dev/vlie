//! verdict: kotlinc 2.4.20 reject h=1315875c687f7daf SMARTCAST_IMPOSSIBLE@7:32
// A mutable property read through a stable value can change between the
// check and the read.
class Box(var name: String?)

fun f(b: Box): Int {
    if (b.name != null) return b.name.length
                            // ^ K17001 qualified-leaf
    return 0
}
