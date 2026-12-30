//! verdict: kotlinc 2.5.0 reject h=d8dd82e4dea97dcd CANNOT_INFER_PARAMETER_TYPE@11:5 CANNOT_INFER_PARAMETER_TYPE@11:5
//! at: K10003@11:5 K10003@11:5
interface Sink<A, B> {
    fun getSecond(): B
    fun putFirst(value: A)
}

fun <A, B> build(block: Sink<A, B>.() -> Unit): Pair<A, B> = TODO()

fun uninformed() {
    build {
        putFirst(getSecond())
    }
}
