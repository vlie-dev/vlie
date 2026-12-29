//! kotlin-module-name: core-lib
//! language-version: 2.4
//! options: -Wextra
//! expect: none
//! tests: J06005 kotlin-internal-overload
//! tests: J13008 kotlin-internal-overload
//! verdict: javac 27.0.1.1 accept h=71d539b03a18522f
// ===== file: Base.kt =====
abstract class Base {
    internal abstract fun read(): Int
    abstract fun read(x: Int): Any
    open var size: Int = 0
        internal set
}
abstract class Mid : Base() {
    override fun read(): Int = 1
    override fun read(x: Int): String = "x"
    override var size: Int = 1
}
// ===== file: Calls.java =====
class Calls extends Mid {
    void use(Mid mid) {
        mid.read(1).length();
        mid.read$core_lib();
        mid.setSize$core_lib(3);
        mid.getSize();
    }
}
