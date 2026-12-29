//! tests: J30002 explicit-constructor-invocation
//! tests: J30002 anonymous-class-creation
//! xlint: deprecation
//! verdict: javac 27.0.1.1 accept h=bd4f94c2e5e42e7c compiler.warn.has.been.deprecated@22:9 compiler.warn.has.been.deprecated@33:16 compiler.warn.has.been.deprecated@33:41
// `super(...)` uses the constructor it invokes, and an anonymous class's
// creation uses its superclass's constructor twice: at `new`, and through
// the constructor the class declares, at its body's `{`.
// ===== file: lib/Definition.java =====
package lib;

public abstract class Definition {
    @Deprecated
    protected Definition(String name, String description) { }

    protected Definition(String name) { }
}
// ===== file: Uses.java =====
import lib.Definition;

class Choice extends Definition {
    Choice(String name, String description) {
        super(name, description);
//      ^^^^^ J30002 explicit-constructor-invocation
    }

    Choice(String name) {
        super(name);
    }
}

class Factory {
    Definition make() {
        return new Definition("n", "d") {};
//             ^^^ J30002 anonymous-class-creation
//                                      ^ J30002 anonymous-class-creation
    }
}
