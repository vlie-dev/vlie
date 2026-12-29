interface Base {
    fun run()
}

fun interface Job : Base { //~ K14007 declared-any-member
    override fun toString(): String
}
