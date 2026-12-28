//! tests: K13008 property-type
//! verdict: kotlinc 2.4.20 reject h=f9924ce5ad12db3c PROPERTY_TYPE_MISMATCH_ON_OVERRIDE@12:37
open class Animal
open class Dog : Animal()
open class Cat : Animal()

abstract class Shelter {
    abstract val resident: Dog
}

abstract class CatShelter : Shelter() {
    abstract override val resident: Cat
                       // ^^^^^^^^ K13008
}
