open class Base

@JvmInline
value class V(val x: Int) : Base() //~ K14026 later-error

fun after() {
    missing() //~ K06004
}
