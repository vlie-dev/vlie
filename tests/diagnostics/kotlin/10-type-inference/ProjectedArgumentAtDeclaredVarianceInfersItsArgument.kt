open class Animal
class Cat : Animal()

class Producer<out T>(val value: T)

fun <X> first(producer: Producer<X>): X = producer.value

fun f(projected: Producer<out Cat>, star: Producer<*>) {
                       // ^^^^^^^ K09018
    val cat: Cat = first(projected)
    val any: Any? = first(star)
}
