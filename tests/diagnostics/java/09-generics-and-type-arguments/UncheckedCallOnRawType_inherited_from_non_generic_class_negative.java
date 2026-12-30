//! tests: J09013 inherited-from-non-generic-class
//! expect: none
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=45edbe5e73e323e8
// A method a non-generic class declares takes no unchecked warning through
// a raw subclass, even when its parameter is parameterized: javac reads the
// declaring class as a supertype of the raw receiver, and a non-generic
// class is never raw.
import java.lang.reflect.Constructor;
import java.util.List;

class RawInherited {
    static class Base {
        void take(List<String> values) {}
    }

    static class Box<T> extends Base {}

    boolean run(Class<?> type, Box raw) {
        raw.take(null);
        for (Constructor constructor : type.getDeclaredConstructors()) {
            if (constructor.isAnnotationPresent(Deprecated.class)) {
                return true;
            }
        }
        return false;
    }
}
