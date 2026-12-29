//! verdict: kotlinc 2.4.20 reject h=3688d74563519927 ARGUMENT_TYPE_MISMATCH@10:24 ARGUMENT_TYPE_MISMATCH@12:18
//! tests: K09007 declared-variance-of-mapped-collection-argument-against-variance
open class Animal
class Cat : Animal()

fun takeMutableAnimals(animals: MutableList<Animal>) {}
fun takeByAnimal(names: Map<Animal, String>) {}

fun f(cats: MutableList<Cat>, namesByCat: MutableMap<Cat, String>) {
    takeMutableAnimals(cats)
 // ^^^^^^^^^^^^^^^^^^^^^^^^ K11003
    takeByAnimal(namesByCat)
 // ^^^^^^^^^^^^^^^^^^^^^^^^ K11003
}
