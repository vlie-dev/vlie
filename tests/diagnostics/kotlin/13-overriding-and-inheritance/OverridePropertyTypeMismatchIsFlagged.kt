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
