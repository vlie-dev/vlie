//! varies: standalone varargs calls without raw arguments
//! tests: J09016 declared-non-reifiable-element
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=9ed7fc8526e1e29e compiler.warn.unchecked.generic.array.creation@20:14 compiler.warn.unchecked.generic.array.creation@22:16 compiler.warn.unchecked.generic.array.creation@24:16 compiler.warn.unchecked.generic.array.creation@26:16
import java.util.List;

class Box<E> {
    @SuppressWarnings("unchecked")
    void add(E... es) {}
}

class Calls {
    @SuppressWarnings("unchecked")
    static void lists(List<String>... ls) {}

    @SuppressWarnings("unchecked")
    static void classes(Class<? extends Exception>... cs) {}

    void run(List<String> a, Box<List<String>> box) {
        lists(a);
        //~^ J09016 declared-non-reifiable-element
        classes(RuntimeException.class);
        //~^ J09016 declared-non-reifiable-element
        classes();
        //~^ J09016 declared-non-reifiable-element
        box.add(a);
        //~^ J09016 declared-non-reifiable-element
    }
}
