open class Base<T>

class Inv<T> : Base<Inv<Inv<T>>>()
   // ^^^ K09017
