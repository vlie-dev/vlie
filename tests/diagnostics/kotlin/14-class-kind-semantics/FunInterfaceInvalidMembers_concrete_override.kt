interface A<T> { fun run(x: T) }

fun interface B : A<String> { //~ K14007 concrete-override
    override fun run(x: String) {}
}
