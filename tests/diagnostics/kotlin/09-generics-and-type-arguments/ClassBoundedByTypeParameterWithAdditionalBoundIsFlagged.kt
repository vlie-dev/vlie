open class A

class Box<T, U : T>(val value: U) where U : A
          // ^ K09011
