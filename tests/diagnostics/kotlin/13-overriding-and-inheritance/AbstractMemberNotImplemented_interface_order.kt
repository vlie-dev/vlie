//! tests: K13005 interface-first
//! tests: K13005 interface-last
interface Shape {
    fun area(): Int
}
open class Base
class Square : Shape, Base() //~ K13005 interface-first
class Circle : Base(), Shape //~ K13005 interface-last
class Done : Shape, Base() {
    override fun area() = 1
}
