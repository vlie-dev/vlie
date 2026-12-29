// Each broken supertype entry reports once, and later declarations are
// still checked.
interface Loop : Loop //~ K13001 recovery
open class Base
object Single
class Sealed
interface Marker

interface Initialized : Base() //~ K13002 recovery
class Nullable : Marker? //~ K13013 recovery
class Object : Single //~ K13014 recovery
class Parameter<T> : T //~ K13015 recovery
class Final : Sealed() //~ K13016 recovery
class Twice : Marker, Marker //~ K13018 recovery
class Many : Base(), Exception() //~ K13017 recovery
class Constructed(val x: Int) {
    constructor() { //~ K13019 recovery
    }
}
class Later : Sealed() //~ K13016
