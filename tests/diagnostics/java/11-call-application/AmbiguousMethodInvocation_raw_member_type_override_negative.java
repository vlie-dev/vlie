//! tests: J11006 raw-member-type-override-is-one-signature
//! expect: none
//! verdict: javac 27.0.1.1 accept h=8f10ffefac4069f6
import java.util.ArrayList;
import java.util.function.Function;

class Outer<T> {
    class Ordered implements Comparable<T> {
        public int compareTo(T o) {
            return 0;
        }
    }

    class Mapped implements Function<T, String> {
        public String apply(T o) {
            return "";
        }
    }

    class Cell extends ArrayList<T> {
        @Override
        public boolean add(T t) {
            return true;
        }
    }
}

// Condition: every member of a raw type is its erasure (JLS 4.8), the raw
// member type's own methods as well as inherited ones, so an override read
// through `Outer.Ordered` and the raw supertype's method it overrides have
// one signature.
@SuppressWarnings({"rawtypes", "unchecked"})
class RawMembers {
    int ordered(Outer.Ordered a) {
        return a.compareTo("x");
    }

    Object mapped(Outer.Mapped a) {
        return a.apply("x");
    }

    boolean cell(Outer.Cell c) {
        return c.add("x");
    }
}
