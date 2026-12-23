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
