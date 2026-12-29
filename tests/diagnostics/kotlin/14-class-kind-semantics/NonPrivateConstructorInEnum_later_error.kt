enum class Mode public constructor(val n: Int) { ON(1) } //~ K14011 later-error

fun after() {
    missing() //~ K06004
}
