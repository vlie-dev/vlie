//! language-version: 2.1
//! kotlin-compiler: 2.1.10
//! tests: K22006 type-parameter-expression
//! verdict: kotlinc 2.1.10 reject h=b7657d1a07259b38 NO_ELSE_IN_WHEN@7:43 NO_ELSE_IN_WHEN@12:5
enum class Mode { READ, WRITE }

fun <T : Mode> expression(mode: T): Int = when (mode) { //~ K22006 type-parameter-expression
    Mode.READ -> 1
}

fun plain(mode: Mode) {
    when (mode) { //~ K22006 type-parameter-expression
        Mode.READ -> {}
    }
}
