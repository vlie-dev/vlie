// ===== file: m/p/S.java =====
package p; public interface S {}
// ===== file: m/q/Classes.kt =====
package q

import p.S

class Plain : S

object Single : S

class Sized(val size: Int) : S

class Defaults(val size: Int = 1) : S

abstract class Base : S

class Outer {
    inner class Inner : S
}

object Factory {
    @JvmStatic
    fun provider(): S = Plain()
}

class Untold {
    companion object {
        fun provider(): S = Plain()
    }
}
// ===== file: m/module-info.java =====
// The service loader reads the class files kotlinc writes.
module m {
    exports p;
    provides p.S with
        q.Plain,
        q.Defaults,
        q.Factory,
        q.Single,
        //~^ J25031 kotlin-object-implementation
        q.Sized,
        //~^ J25030 kotlin-constructor-takes-parameters
        q.Base,
        //~^ J25010 kotlin-abstract-implementation
        q.Outer.Inner,
        //~^ J25032 kotlin-inner-class
        q.Untold;
        //~^ J25010 kotlin-provider-method-not-static
}
