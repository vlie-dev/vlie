//! tests: J11009 raw-types
//! xlint: overloads
//! verdict: javac 27.0.1.1 accept h=51bf37dab0974a77 compiler.warn.potentially.ambiguous.overload@11:10 compiler.warn.potentially.ambiguous.overload@23:10 compiler.warn.potentially.ambiguous.overload@28:10 compiler.warn.potentially.ambiguous.overload@40:10 compiler.warn.potentially.ambiguous.overload@44:10 compiler.warn.potentially.ambiguous.overload@48:10 compiler.warn.potentially.ambiguous.overload@60:10 compiler.warn.potentially.ambiguous.overload@79:10 compiler.warn.potentially.ambiguous.overload@83:10 compiler.warn.potentially.ambiguous.overload@87:10
import java.util.ArrayList;
import java.util.List;
import java.util.function.Consumer;
import java.util.function.Function;

class RawParameter {
    void n(Comparable<String> x, Consumer<String> c) {}
    void n(Comparable x, Function<String, Integer> f) {}
    //~^ J11009 raw-types
}

interface Sink<T> {
    void m(Consumer<T> c);
}

interface Mapper<T> {
    void m(Function<T, T> f);
}

abstract class RawSuperinterface implements Sink, Mapper<String> {}
//       ^^^^^ J11009 raw-types

class WildcardAgainstRaw {
    void s(List<?> l, Consumer<String> c) {}
    void s(List l, Function<String, Integer> f) {}
    //~^ J11009 raw-types
}

// Condition: a class whose supertype clause names a raw type is a subtype
// of that raw type and of its raw supertypes.
class RawList extends ArrayList {}

class Boxed<T> extends ArrayList {}

class RawClause {
    void list(List l, Consumer<String> c) {}
    void list(RawList l, Function<String, Integer> f) {}
    //~^ J11009 raw-types

    void raw(List l, Consumer<String> c) {}
    void raw(Boxed<String> b, Function<String, Integer> f) {}
    //~^ J11009 raw-types

    void same(Boxed<?> b, Consumer<String> c) {}
    void same(Boxed<String> b, Function<String, Integer> f) {}
    //~^ J11009 raw-types
}

// Condition: a non-generic class below a raw one keeps the arguments its own
// clause names.
class Strings extends ArrayList<String> {}

class AboveStrings<T> extends Strings {}

class ParameterizedAboveRaw {
    void list(List<String> l, Consumer<String> c) {}
    void list(AboveStrings<Integer> a, Function<String, Integer> f) {}
    //~^ J11009 raw-types
}

// Condition: a member type reached through a raw enclosing type is a subtype
// of the raw supertype, and one reached through a parameterized enclosing
// type, or a subclass of one, of the parameterized supertype.
class Outer<T> {
    class Inner implements Comparable<T> {
        public int compareTo(T o) {
            return 0;
        }
    }
}

class StringOuter extends Outer<String> {}

class Enclosing {
    void raw(Comparable c, Consumer<String> k) {}
    void raw(Outer.Inner i, Function<String, Integer> f) {}
    //~^ J11009 raw-types

    void parameterized(Comparable<String> c, Consumer<String> k) {}
    void parameterized(Outer<String>.Inner i, Function<String, Integer> f) {}
    //~^ J11009 raw-types

    void inherited(Comparable<String> c, Consumer<String> k) {}
    void inherited(StringOuter.Inner i, Function<String, Integer> f) {}
    //~^ J11009 raw-types
}
