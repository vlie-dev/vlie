interface A { fun run(x: Int) }

fun interface B : A { //~ K14007 inherited-abstract-overload
    fun run(x: String)
}
