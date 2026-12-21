class Sealed

open class Openable

abstract class Base

class A : Sealed()
       // ^^^^^^ K13002

class B : Openable()

class C : Base()
