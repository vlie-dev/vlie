interface Base {
    override fun hashCode(): Int
}

fun interface Job : Base { //~ K14007 inherited-any-member
    fun run()
}
