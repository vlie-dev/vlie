//! verdict: kotlinc 2.4.20 reject h=1bcad67a69f140ed IMPLICIT_NOTHING_RETURN_TYPE@3:5
//! tests: K10002 throw-body
fun rethrow(e: RuntimeException) = throw e
                              // ^^^^^^^^^ K10002
