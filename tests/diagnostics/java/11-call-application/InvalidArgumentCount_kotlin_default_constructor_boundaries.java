//! kotlin-module-name: models
//! verdict: javac 27.0.1.1 reject h=f45c8f3e06b18297 compiler.err.cant.apply.symbol(compiler.misc.arg.length.mismatch,kindname.constructor)@26:37 compiler.err.cant.apply.symbol(compiler.misc.arg.length.mismatch,kindname.constructor)@28:22 compiler.err.cant.apply.diamond.1(compiler.misc.diamond,-)@30:30 compiler.err.cant.apply.symbol(compiler.misc.arg.length.mismatch,kindname.constructor)@32:29
// ===== file: Models.kt =====
data class Data(val a: Int = 0)
open class Base(val a: Int = 0)
class Secondary(val a: Int = 0) {
    constructor(s: String) : this(s.length)
}
class Overloaded @JvmOverloads constructor(val a: Int = 0, val b: Int = 0)
class Internal internal constructor(val a: Int = 0)
class Private private constructor(val a: Int = 0)
class Sealed<T> private constructor(val value: T)
class Outer {
    inner class Inner(val a: Int = 0)
}
class NotPrimary {
    constructor(a: Int = 0)
}
// ===== file: Use.java =====
class Use extends Base {
    Use() { super(); }
    Data data = new Data();
    Secondary secondary = new Secondary();
    Overloaded overloaded = new Overloaded();
    Internal internal = new Internal();
    Outer.Inner inner = new Outer().new Inner();
//                      ^ J11001 kotlin-default-constructor
    Private hidden = new Private();
//                   ^ J11001 kotlin-default-constructor
    Sealed<Object> diamond = new Sealed<>();
//                           ^ J10001 hidden-constructor-diamond
    NotPrimary notPrimary = new NotPrimary();
//                          ^ J11001 kotlin-default-constructor
}
