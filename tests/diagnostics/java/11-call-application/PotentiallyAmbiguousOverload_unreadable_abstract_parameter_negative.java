//! tests: J11009 unreadable-abstract-parameter
//! xlint: overloads
//! verdict: javac 25.0.5 reject h=e271af9d6fe1f60d compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@11:14 compiler.warn.potentially.ambiguous.overload@19:10
import java.util.function.Consumer;

interface First {
    void run(String s);
}

interface Second {
    void run(Missing m);
    //~^ J06007
}

interface Combined extends First, Second {}

class Use {
    void f(Combined a) {}
    void f(Consumer<String> b) {}
}
