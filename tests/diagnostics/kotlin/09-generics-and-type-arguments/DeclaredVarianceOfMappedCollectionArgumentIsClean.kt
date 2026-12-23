//! expect: none
open class Animal
class Cat : Animal()

fun takeAnimals(animals: List<Animal>) {}
fun takeAnimalsByName(animals: Map<String, Animal>) {}

fun f(cats: MutableList<Cat>, catsByName: MutableMap<String, Cat>) {
    takeAnimals(cats)
    takeAnimalsByName(catsByName)
}
