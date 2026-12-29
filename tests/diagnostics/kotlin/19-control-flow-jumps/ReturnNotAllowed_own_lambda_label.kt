//! tests: K19009 own-lambda-label
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=c58df75bc1c3e85a
fun runNonInline(block: () -> Unit) {
    block()
}

fun f() {
    runNonInline(myLabel@{ return@myLabel })
}
