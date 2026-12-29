//! verdict: javac 27.0.1.1 reject h=b8c75e3c2e4d90a6 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@6:49
interface UseNumber<T extends Number> {}

class Narrow {
    static UseNumber<? extends Integer> narrow(UseNumber<? extends Comparable<?>> obj) {
        UseNumber<? extends Integer> narrowed = obj;
                                             // ^^^ J08001 wildcard-outside-its-declared-bound
        return narrowed;
    }
}
