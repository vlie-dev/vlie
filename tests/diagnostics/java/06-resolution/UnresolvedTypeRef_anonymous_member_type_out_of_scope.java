//! verdict: javac 27.0.1.1 reject h=cf30220084949363 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@18:20
abstract class Base {
    abstract Object make();
}

class Outside {
    Base inside() {
        return new Base() {
            Object make() {
                return new Entry();
            }

            final class Entry {}
        };
    }

    Object outside() {
        return new Entry();
            //     ^^^^^ J06007 anonymous-member-type-out-of-scope
    }
}
