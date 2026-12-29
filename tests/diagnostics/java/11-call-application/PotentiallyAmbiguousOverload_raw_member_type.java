//! tests: J11009 raw-types
//! xlint: overloads
//! verdict: javac 27.0.1.1 accept h=d58a1a42af33eb91 compiler.warn.potentially.ambiguous.overload@33:10 compiler.warn.potentially.ambiguous.overload@37:10 compiler.warn.potentially.ambiguous.overload@41:10 compiler.warn.potentially.ambiguous.overload@45:10
import java.util.function.Consumer;
import java.util.function.Function;

// Condition: a member type reached through a raw enclosing type, at one level
// or two, is a subtype of its class's raw supertype, and an inner supertype
// built through a parameterized enclosing type or a subclass of one takes
// that type's argument.
class Outer<T> {
    class Inner<U> implements Comparable<T> {
        public int compareTo(T o) {
            return 0;
        }
    }

    class Echo extends Inner<T> {}

    class Mid {
        class In implements Comparable<T> {
            public int compareTo(T o) {
                return 0;
            }
        }
    }
}

class StringOuter extends Outer<String> {}

class RawMemberType {
    void inner(Comparable c, Consumer<String> k) {}
    void inner(Outer.Inner i, Function<String, Integer> f) {}
    //~^ J11009 raw-types

    void twoLevel(Comparable c, Consumer<String> k) {}
    void twoLevel(Outer.Mid.In i, Function<String, Integer> f) {}
    //~^ J11009 raw-types

    void echo(Comparable<String> c, Consumer<String> k) {}
    void echo(Outer<String>.Echo e, Function<String, Integer> f) {}
    //~^ J11009 raw-types

    void inherited(Comparable<String> c, Consumer<String> k) {}
    void inherited(StringOuter.Echo e, Function<String, Integer> f) {}
    //~^ J11009 raw-types
}
