//! tests: K23001 unresolved-type
fun f(e: MyError) {
      // ^^^^^^^ K06001
    throw e
}
