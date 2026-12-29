//! verdict: kotlinc 2.4.20 reject h=e39a553f28c90335 VAL_OR_VAR_ON_CATCH_PARAMETER@4:14 VAL_OR_VAR_ON_CATCH_PARAMETER@6:14
fun f() {
    try {
    } catch (val e: IllegalStateException) {
          // ^^^ K02008 val-or-var-on-catch-param
    } catch (var e: Exception) {
          // ^^^ K02008 val-or-var-on-catch-param
    }
}
