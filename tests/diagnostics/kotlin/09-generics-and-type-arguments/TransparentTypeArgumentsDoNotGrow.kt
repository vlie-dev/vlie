//! tests: K09017 transparent-arguments
//! expect: none
open class Base<T>
class OutProj<T> : Base<OutProj<out T>>()
class InProj<T> : Base<InProj<in T>>()
class Dnn<T> : Base<Dnn<T & Any>>()

class Qual<T> : Base<Qual<List<T>>.Inner>() {
    inner class Inner
}
