//! verdict: javac 27.0.1.1 reject h=91b204e13fef0896 compiler.err.cant.apply.symbols(-,kindname.method)@17:20
// A local class's methods live in the body that declares it: a call
// through it selects once among its own `f(int)` and the `f(boolean)` it
// inherits from `Base`, so an argument neither takes is one
// `cant.apply.symbols`, and `f(true)` and `f(1)` each select a method.
class LocalSelection {
    static class Base {
        void f(boolean b) {}
    }

    static class Arg {}

    void m() {
        class Local extends Base {
            void f(int a) {}
        }
        new Local().f(new Arg()); //~ J11002 local-class-own-and-inherited-methods
        new Local().f(true);
        new Local().f(1);
    }
}
