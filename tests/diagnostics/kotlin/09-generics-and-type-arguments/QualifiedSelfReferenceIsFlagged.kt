package model
open class Base<T>
class Inv<T> : Base<model.Inv<model.Inv<T>>>()
   // ^^^ K09017
