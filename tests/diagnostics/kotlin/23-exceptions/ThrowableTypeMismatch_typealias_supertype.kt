//! expect: none
//! tests: K23001 typealias-supertype
typealias MyEx = RuntimeException

class ViaAlias : MyEx()

fun f() {
    try {
        throw ViaAlias()
    } catch (e: ViaAlias) {
    }
}
