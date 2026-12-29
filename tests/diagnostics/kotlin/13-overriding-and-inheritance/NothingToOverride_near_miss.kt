//! tests: K13003 near-miss
//! tests: K13004 near-miss
//! tests: K13005 near-miss
//! tests: K13006 near-miss
//! tests: K13007 near-miss
//! tests: K13008 near-miss
//! tests: K13009 near-miss
//! tests: K13010 near-miss
//! tests: K13012 near-miss
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=bb1ea7d48705c6c4
interface Shape {
    val name: String
    val tag: Number
    var size: Int

    fun area(scale: Int = 1): Number

    suspend fun load()

    fun label(): String = ""
}

open class Base : Shape {
    override val name: String = ""
    override val tag: Number = 1
    override var size: Int = 0

    override fun area(scale: Int): Number = scale

    override suspend fun load() {}

    override fun label(): String = ""
}

class Leaf : Base(), Shape {
    override var name: String = ""
    override val tag: Int = 2
    override var size: Int = 0

    override fun area(scale: Int): Int = scale

    override suspend fun load() = super.load()

    override fun label(): String = super<Base>.label()

    fun twice() = super.area(2)
}
