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
