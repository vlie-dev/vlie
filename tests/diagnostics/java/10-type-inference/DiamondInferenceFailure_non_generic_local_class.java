//! verdict: javac 27.0.1.1 reject h=dc527a45024b53e0 compiler.err.cant.apply.diamond.1(compiler.misc.diamond.non.generic,-)@5:23
class Plain {
    static Object make() {
        class Box {}
        return new Box<>();
            // ^^^^^^^^^^^ J10001 non-generic-local-class
    }
}
