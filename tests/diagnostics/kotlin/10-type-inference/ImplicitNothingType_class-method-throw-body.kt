//! verdict: kotlinc 2.4.20 reject h=bb86d4186b4df96d IMPLICIT_NOTHING_RETURN_TYPE@4:9
//! tests: K10002 class-method-throw-body
class C {
    fun boom(e: RuntimeException) = throw e
                               // ^^^^^^^^^ K10002
}
