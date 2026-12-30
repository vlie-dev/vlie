//! tests: K07003 member-specific-supertype
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=2043dc85a7b0878f
open class Shape {
    open fun area(): Int = 1
}

interface Printable {
    fun print(): String = "shape"
}

class Square : Shape(), Printable {
    override fun area(): Int = super.area() + 1
    override fun print(): String = super.print()
}
