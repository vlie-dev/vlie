//! tests: J11002 partly-unresolved-argument-leaves-the-call-unknown
//! verdict: javac 25.0.5 reject h=580460883186147d compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@44:17 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@49:24 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@54:17
// An array or a type argument that didn't resolve leaves the call as open as a
// wholly unresolved argument does: `Missing[]` can be a `String[]`. It can also
// apply an overload in an earlier phase than the type it stands for would, as
// `phase(String, int)` beside `phase(Object, Integer)`, which boxes. An
// argument whose type is known selects its overload as ever.
import java.util.Collection;
import java.util.List;

class PartlyUnresolved {
    static class First {
        void first() {}
    }

    static class Second {
        void second() {}
    }

    First array(String[] values) {
        return null;
    }

    Second array(Object[] values) {
        return null;
    }

    First element(List<String> values) {
        return null;
    }

    Second element(Collection<?> values) {
        return null;
    }

    First phase(String value, int count) {
        return null;
    }

    Second phase(Object value, Integer count) {
        return null;
    }

    void arrays(MissingType[] values) {
             // ^^^^^^^^^^^ J06007 partly-unresolved-argument-leaves-the-call-unknown
        array(values).second();
    }

    void elements(List<MissingType> values) {
                    // ^^^^^^^^^^^ J06007 partly-unresolved-argument-leaves-the-call-unknown
        element(values).second();
    }

    void phases(MissingType value) {
             // ^^^^^^^^^^^ J06007 partly-unresolved-argument-leaves-the-call-unknown
        phase(value, 1).second();
    }

    void known(String[] strings, Object[] objects, String text, Object value) {
        array(strings).first();
        array(objects).second();
        phase(text, 1).first();
        phase(value, 1).second();
    }
}
