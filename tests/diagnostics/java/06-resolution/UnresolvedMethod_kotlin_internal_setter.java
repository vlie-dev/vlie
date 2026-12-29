//! kotlin-module-name: core-lib
//! verdict: javac 27.0.1.1 reject h=34dff0a3966e8b50 compiler.err.cant.resolve.location.args(compiler.misc.location.1,kindname.method)@14:10
// ===== file: Base.kt =====
open class Base {
    open var size: Int = 0
        internal set
}
class Derived : Base() {
    override var size: Int = 1
}
// ===== file: Calls.java =====
class Calls {
    void use(Derived x) {
        x.setSize(3);
     // ^^^^^^^^^^^^ J06005 method-missing-on-source-type
        x.setSize$core_lib(3);
    }
}
