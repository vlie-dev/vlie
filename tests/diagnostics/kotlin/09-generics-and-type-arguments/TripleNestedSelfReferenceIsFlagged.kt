open class Base<T>

class Tri<T> : Base<Tri<Tri<Tri<T>>>>()
   // ^^^ K09017
