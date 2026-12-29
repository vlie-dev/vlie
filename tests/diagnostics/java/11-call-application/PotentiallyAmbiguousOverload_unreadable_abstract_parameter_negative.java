//! tests: J11009 unreadable-abstract-parameter
//! xlint: overloads
//! verdict: javac 27.0.1.1 reject h=7ee7441426a3e516 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@11:14 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@18:14 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@23:22 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@28:14 compiler.warn.potentially.ambiguous.overload@34:10 compiler.warn.potentially.ambiguous.overload@37:10 compiler.warn.potentially.ambiguous.overload@45:18
import java.util.function.Consumer;

interface First {
    void run(String s);
}

interface Second {
    void run(Missing m);
    //~^ J06007
}

interface Combined extends First, Second {}

interface DeclaredAbstract extends First {
    void run(Missing m);
    //~^ J06007
}

interface DeclaredDefault extends First {
    default void run(Missing m) {}
    //~^ J06007
}

interface LoneUnreadable {
    void run(Missing m);
    //~^ J06007
}

class Use {
    void f(Combined a) {}
    void f(Consumer<String> b) {}

    void g(DeclaredAbstract a) {}
    void g(Consumer<String> b) {}

    void h(DeclaredDefault a) {}
    void h(Consumer<String> b) {}

    void m() {
        Object o = new Object() {
            void f(LoneUnreadable a) {}
            void f(Consumer<String> b) {}
        };
    }
}
