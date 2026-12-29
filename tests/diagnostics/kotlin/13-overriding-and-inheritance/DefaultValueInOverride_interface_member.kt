//! tests: K13011 interface-member
interface Codec {
    fun encode(s: String, pretty: Boolean)
}

class Json : Codec {
    override fun encode(s: String, pretty: Boolean = false) {}
                                // ^^^^^^^^^^^^^^^^^^^^^^^ K13011
}
