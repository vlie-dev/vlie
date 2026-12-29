//! verdict: kotlinc 2.4.20 reject h=6cc631582b0cb020 VAL_OR_VAR_ON_CATCH_PARAMETER@4:14
fun f(): Int {
    try {
    } catch (val e: Exception) {
          // ^^^ K02008 continues-after-val-var
    }
    return 1
}
