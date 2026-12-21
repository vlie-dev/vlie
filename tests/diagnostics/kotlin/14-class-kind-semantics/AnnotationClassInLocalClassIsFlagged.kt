fun f() {
    class Local {
        annotation class Nested
                      // ^^^^^^ K14019
    }
}
