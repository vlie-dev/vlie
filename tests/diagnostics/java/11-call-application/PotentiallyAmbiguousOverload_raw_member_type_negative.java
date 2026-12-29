//! tests: J11009 no-unchecked-conversion
//! expect: none
//! xlint: overloads
//! verdict: javac 27.0.1.1 accept h=e5f439b7c2e2b7d3
import java.util.function.Consumer;
import java.util.function.Function;

// Condition: a member type reached through a raw enclosing type, at one level
// or two, has its class's raw supertype, which only unchecked conversion
// relates to a parameterization, `?` included.
class Outer<T> {
    class Inner<U> implements Comparable<T> {
        public int compareTo(T o) {
            return 0;
        }
    }

    class Mid {
        class In implements Comparable<T> {
            public int compareTo(T o) {
                return 0;
            }
        }
    }
}

class RawMemberType {
    void wildcard(Comparable<?> c, Consumer<String> k) {}
    void wildcard(Outer.Inner i, Function<String, Integer> f) {}

    void parameterized(Comparable<String> c, Consumer<String> k) {}
    void parameterized(Outer.Inner i, Function<String, Integer> f) {}

    void twoLevel(Comparable<?> c, Consumer<String> k) {}
    void twoLevel(Outer.Mid.In i, Function<String, Integer> f) {}

    void twoLevelParameterized(Comparable<String> c, Consumer<String> k) {}
    void twoLevelParameterized(Outer.Mid.In i, Function<String, Integer> f) {}
}
