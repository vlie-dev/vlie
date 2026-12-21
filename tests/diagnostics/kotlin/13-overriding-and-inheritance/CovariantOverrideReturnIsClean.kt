//! expect: none
open class Animal
open class Dog : Animal()

abstract class Shelter {
    abstract fun adopt(): Animal
}

abstract class DogShelter : Shelter() {
    abstract override fun adopt(): Dog
}
