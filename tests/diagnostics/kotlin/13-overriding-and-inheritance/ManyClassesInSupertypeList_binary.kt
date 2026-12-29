//! tests: K13017 binary
open class Base

class Derived : Base(), java.util.Random() //~ K13017 binary
