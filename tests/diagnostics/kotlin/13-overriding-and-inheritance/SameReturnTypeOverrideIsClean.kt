//! expect: none
interface Producer {
    fun make(): String
}

class StringProducer : Producer {
    override fun make(): String = ""
}
