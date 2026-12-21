//! expect: none
interface Named {
    val label: String
    fun render(): String
}

open class Widget {
    open fun draw() {}
}

class Button : Widget(), Named {
    override val label: String = "b"
    override fun render(): String = label
    override fun draw() {}
}
