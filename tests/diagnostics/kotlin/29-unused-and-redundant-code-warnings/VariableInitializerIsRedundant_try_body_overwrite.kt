//! options: -Wextra
//! verdict: kotlinc 2.4.20 accept h=6acc9040071d4051 VARIABLE_INITIALIZER_IS_REDUNDANT@5:17
fun overwritten(): Int {
    try {
        var x = 0
//              ^ K29004 try-body-overwrite
        x = 1
        return x
    } finally {
    }
}
