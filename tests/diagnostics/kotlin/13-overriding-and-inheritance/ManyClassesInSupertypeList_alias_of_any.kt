//! tests: K13017 alias-of-any
//! verdict: kotlinc 2.5.0 reject h=9a8ed3dc6435a8a6 MANY_CLASSES_IN_SUPERTYPE_LIST@9:25
typealias Top = Any

open class Base

class Aliased : Base(), Top()

class Written : Base(), Any() //~ K13017 alias-of-any
