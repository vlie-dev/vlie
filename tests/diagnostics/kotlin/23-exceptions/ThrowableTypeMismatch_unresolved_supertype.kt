//! tests: K23001 unresolved-supertype
class Orphan : Missing()
            // ^^^^^^^ K06001

fun f() {
    try {
        throw Orphan()
    } catch (e: Orphan) {
    }
}
