//! tests: J23002 local-class-default-constructor
//! verdict: javac 27.0.1.1 reject h=951d4f1068d78868 compiler.err.unreported.exception.default.constructor@17:9 compiler.err.unreported.exception.default.constructor@20:9
// A local class that declares no constructor has a default one whose
// `super()` may throw what its superclass's constructor throws, which it
// can't declare (JLS 8.8.9); a local class whose constructor declares it,
// or whose superclass's constructor throws an unchecked type, reports none.
class Outer {
    static class Thrower {
        Thrower() throws Exception { }
    }

    static class Quiet {
        Quiet() throws IllegalStateException { }
    }

    void m() {
        class Plain extends Thrower {
//      ^ J23002 local-class-default-constructor
        }
        class Fielded extends Thrower {
//      ^ J23002 local-class-default-constructor
            int count;
        }
        class Declared extends Thrower {
            Declared() throws Exception { }
        }
        class Unchecked extends Quiet {
        }
    }
}
