//! expect: none
open class Animal
open class Dog : Animal()

abstract class Shelter {
    abstract val resident: Animal
}

abstract class DogShelter : Shelter() {
    abstract override val resident: Dog
}
