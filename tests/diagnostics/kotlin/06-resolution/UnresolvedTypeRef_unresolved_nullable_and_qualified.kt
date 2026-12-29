//! verdict: kotlinc 2.4.20 reject h=97be16c5a180d116 UNRESOLVED_REFERENCE@3:10 UNRESOLVED_REFERENCE@3:29
//! tests: K06001 unresolved-nullable-and-qualified
fun f(a: Widget?, b: kotlin.NoSuchBuiltin, c: Int?): String? {
      // ^^^^^^ K06001
                         // ^^^^^^^^^^^^^ K06001
    return null
}
