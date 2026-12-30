//! release: 11
//! tests: J27014 non-reifiable-instanceof-below-release-16
//! varies: an inner class of a generic class, raw and plain
//! verdict: javac 27.0.1.1 reject h=2bc5e773098a9612 compiler.err.feature.not.supported.in.source.plural(compiler.misc.feature.reifiable.types.instanceof,-)@14:22
class Outer<E> {
    class GenericInner<X> {
        boolean raw(Object o) {
            return o instanceof GenericInner;
        }
    }

    class PlainInner {
        boolean parameterized(Object o) {
            return o instanceof PlainInner;
            //~^ J27014 non-reifiable-instanceof-below-release-16
        }
    }
}
