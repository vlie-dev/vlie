//! verdict: kotlinc 2.5.0 accept h=e4a479bb406e611d
//! tests: K02011 applicable-modifiers
//! expect: none
const val LIMIT: Int = 10
class Holder(private val data: Int) {
    lateinit var label: String
    fun join(vararg xs: Int): Int = xs.size + data
}
