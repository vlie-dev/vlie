//! verdict: kotlinc 2.4.20 accept h=82f5d2a7c6822f8f REDUNDANT_PROJECTION@10:27
//! tests: K10004 projected-argument-at-declared-variance-infers-its-argument
open class Animal
class Cat : Animal()

class Producer<out T>(val value: T)

fun <X> first(producer: Producer<X>): X = producer.value

fun f(projected: Producer<out Cat>, star: Producer<*>) {
                       // ^^^^^^^ K09018
    val cat: Cat = first(projected)
    val any: Any? = first(star)
}
