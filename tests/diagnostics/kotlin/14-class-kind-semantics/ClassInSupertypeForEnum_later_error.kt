open class Base

enum class Mode : Base() { ON } //~ K14018 later-error

fun after() {
    missing() //~ K06004
}
