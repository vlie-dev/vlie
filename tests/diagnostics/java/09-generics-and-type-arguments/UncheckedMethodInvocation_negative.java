//! tests: J09017 checked-or-unbounded-formal
//! expect: none
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=0134e615143ff787
import java.util.List;

class Calls {
    static void plain(List<String> l) {}

    static void wild(List<?> l) {}

    static void anything(List<? extends Object> l) {}

    @SuppressWarnings("rawtypes")
    static void raw(List l) {}

    static void object(Object o) {}

    static <T> void any(T t) {}

    @SuppressWarnings("rawtypes")
    void run(List raw, List<String> typed) {
        wild(raw);
        anything(raw);
        raw(raw);
        object(raw);
        any(raw);
        plain(typed);
        plain(null);
    }
}
