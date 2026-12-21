open class A
open class B

class Box<T : A>(val value: T) where T : B
       // ^ K09008
