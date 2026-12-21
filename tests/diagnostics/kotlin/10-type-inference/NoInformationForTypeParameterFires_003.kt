class Box<T>

fun <A, B> makeBoth(a: A): Box<B> = TODO()

fun useMakeBoth() {
    val p = makeBoth(1)
         // ^^^^^^^^^^^ K10003
}
