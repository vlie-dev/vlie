// ===== file: Base.kt =====
interface Shape {
    fun area(): Int
}
abstract class Base
abstract class Outline : Shape, Base()
// ===== file: Child.java =====
class Child extends Outline {} //~ J13008 through-abstract-superclass
class Done extends Outline {
    public int area() { return 1; }
}
