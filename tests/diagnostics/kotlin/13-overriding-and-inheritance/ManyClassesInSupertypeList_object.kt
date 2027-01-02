//! tests: K13017 object
//! tests: K13017 object-and-interface
//! verdict: kotlinc 2.5.0 reject h=c37e75ad4930ad42 SINGLETON_IN_SUPERTYPE@10:17 MANY_CLASSES_IN_SUPERTYPE_LIST@10:25 SINGLETON_IN_SUPERTYPE@14:16
open class Base

object Single

interface Marker

class Derived : Single, Base()
             // ^^^^^^ K13014
                     // ^^^^ K13017 object

class Marked : Single, Marker
            // ^^^^^^ K13014
