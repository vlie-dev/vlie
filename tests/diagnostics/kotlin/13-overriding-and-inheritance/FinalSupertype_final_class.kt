//! tests: K13016 final-class
class Sealed

open class Openable

abstract class Base

class A : Sealed()
       // ^^^^^^ K13016

class B : Openable()

class C : Base()
