//! verdict: kotlinc 2.4.20 reject h=3a076118d2cafd80 UNSUPPORTED_FEATURE@3:5
fun count(): Int {
    typealias Count = Int //~ K27015 local-type-alias-without-opt-in
    return 1
}
