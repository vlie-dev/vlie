//! tests: K13007 return-type
//! verdict: kotlinc 2.4.20 reject h=432b61803e88263b RETURN_TYPE_MISMATCH_ON_OVERRIDE@12:36
open class Animal
open class Dog : Animal()
open class Cat : Animal()

abstract class Shelter {
    abstract fun adopt(): Dog
}

abstract class CatShelter : Shelter() {
    abstract override fun adopt(): Cat
                       // ^^^^^ K13007
}
