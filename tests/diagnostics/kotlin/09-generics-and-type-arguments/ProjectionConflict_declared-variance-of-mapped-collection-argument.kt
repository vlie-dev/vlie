//! verdict: kotlinc 2.4.20 accept h=6e9e13a9bcb68865
//! tests: K09007 declared-variance-of-mapped-collection-argument
//! expect: none
open class Animal
class Cat : Animal()

fun takeAnimals(animals: List<Animal>) {}
fun takeAnimalsByName(animals: Map<String, Animal>) {}

fun f(cats: MutableList<Cat>, catsByName: MutableMap<String, Cat>) {
    takeAnimals(cats)
    takeAnimalsByName(catsByName)
}
