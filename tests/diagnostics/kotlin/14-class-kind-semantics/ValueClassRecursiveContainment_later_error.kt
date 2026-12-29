@JvmInline
value class A(val a: A) //~ K14025 later-error

fun after() {
    missing() //~ K06004
}
