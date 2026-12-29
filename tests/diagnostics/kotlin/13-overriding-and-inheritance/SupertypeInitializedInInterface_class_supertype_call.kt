//! tests: K13002 class-supertype-call
//! expect: none
open class Base
interface Marker
class Derived : Base(), Marker
interface Narrow : Marker
