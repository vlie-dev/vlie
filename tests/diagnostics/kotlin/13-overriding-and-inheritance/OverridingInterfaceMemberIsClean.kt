//! expect: none
interface Contract {
    fun run()
    val id: Int
}

class Impl : Contract {
    override fun run() {}
    override val id: Int = 7
}
