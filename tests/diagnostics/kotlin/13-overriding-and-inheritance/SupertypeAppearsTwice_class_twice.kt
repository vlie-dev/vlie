//! tests: K13018 class-twice
open class Base

class Derived : Base(), Base()
//~^ K13018 class-twice
//~^^ K13017
