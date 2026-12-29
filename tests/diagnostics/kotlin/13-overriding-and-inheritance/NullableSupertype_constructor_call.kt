//! tests: K13013 constructor-call
open class Base

class Derived : Base?() //~ K13013 constructor-call
