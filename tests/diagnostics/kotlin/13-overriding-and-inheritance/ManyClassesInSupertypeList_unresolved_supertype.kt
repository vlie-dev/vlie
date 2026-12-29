//! tests: K13017 unresolved-supertype
open class Base

class Derived : Base(), Missing() //~ K06001
