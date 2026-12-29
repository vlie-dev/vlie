//! tests: K13017 second-class
open class First

open class Second

interface Trait

class Multi : First(), Second()
                    // ^^^^^^ K13017

class OneClassOneTrait : First(), Trait
