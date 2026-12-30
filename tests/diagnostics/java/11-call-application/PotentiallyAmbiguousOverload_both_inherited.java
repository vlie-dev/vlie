//! tests: J11009 both-inherited
//! xlint: overloads
//! verdict: javac 27.0.1.1 accept h=c005dca00c9a5802 compiler.warn.potentially.ambiguous.overload@15:10 compiler.warn.potentially.ambiguous.overload@18:1 compiler.warn.potentially.ambiguous.overload@21:1 compiler.warn.potentially.ambiguous.overload@26:1 compiler.warn.potentially.ambiguous.overload@33:10
import java.util.function.Consumer;
import java.util.function.Function;

interface First {
    default void m(Consumer<String> c) {}
}

interface Second {
    default void m(Function<String, Integer> f) {}
}

abstract class Both implements First, Second {}
//       ^^^^^ J11009 both-inherited

interface Joined extends First, Second {}
//~^ J11009 both-inherited

enum Kind implements First, Second {
//~^ J11009 both-inherited
    ONE
}

record Point(int x) implements First, Second {}
//~^ J11009 both-inherited

abstract class Super {
    abstract void m(Consumer<String> c);
}

abstract class Mixed extends Super implements Second {}
//       ^^^^^ J11009 both-inherited
