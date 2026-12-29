//! verdict: kotlinc 2.4.20 accept h=74fcf5279c8ca696
//! tests: K06001 inherited-type-alias-as-supertype
//! language-version: 2.4
//! expect: none
// ===== file: Defaults.kt =====
package lib

open class Defaults {
    open class Target {
        open fun hook(): Int = 1
    }

    typealias Alias = Target
}
// ===== file: Use.kt =====
package app

import lib.*

class Inherits : Defaults() {
    class Child : Alias() {
        override fun hook(): Int = super.hook() + 1
    }
}

class Qualified : Defaults.Alias() {
    override fun hook(): Int = 2
}

class Shadows : Defaults() {
    open class Alias {
        open fun own(): Int = 3
    }

    class Child : Alias() {
        override fun own(): Int = 4
    }
}
