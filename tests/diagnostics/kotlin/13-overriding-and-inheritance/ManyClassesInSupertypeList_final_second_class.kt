//! tests: K13017 final-second-class
open class Base

enum class Color { RED }

class Derived : Base(), Color
//~^ K13017 final-second-class
//~^^ K13016
