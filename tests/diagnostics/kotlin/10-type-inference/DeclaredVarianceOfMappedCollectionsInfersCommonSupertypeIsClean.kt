//! expect: none
open class Animal
class Cat : Animal()
class Dog : Animal()

fun <X> either(first: List<X>, second: List<X>): X = first[0]

fun <K, V> merged(first: Map<K, V>, second: Map<K, V>): V? = first[second.keys.first()]

fun f(
    cats: MutableList<Cat>,
    dogs: MutableList<Dog>,
    readOnlyDogs: List<Dog>,
    catsByName: MutableMap<String, Cat>,
    dogsByName: MutableMap<String, Dog>,
) {
    val fromMutable: Animal = either(cats, dogs)
    val fromMixed: Animal = either(cats, readOnlyDogs)
    val fromMaps: Animal? = merged(catsByName, dogsByName)
}
