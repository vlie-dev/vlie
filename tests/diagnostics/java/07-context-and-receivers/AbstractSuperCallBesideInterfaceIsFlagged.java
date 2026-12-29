//! verdict: javac 27.0.1.1 reject h=54ad344c1ddec18b compiler.err.abstract.cant.be.accessed.directly(-,kindname.method)@13:14
// `super.m()` means the superclass's method, whatever interfaces declare it.
abstract class Base {
    abstract void m();
}

interface I {
    void m();
}

abstract class Sub extends Base implements I {
    void run() {
        super.m();
//      ^^^^^^^^^ J07005
    }
}
