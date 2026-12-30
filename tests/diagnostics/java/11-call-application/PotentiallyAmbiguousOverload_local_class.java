//! tests: J11009 local-class
//! xlint: overloads
//! verdict: javac 27.0.1.1 accept h=f3ba9d4f91afed4d compiler.warn.potentially.ambiguous.overload@24:18 compiler.warn.potentially.ambiguous.overload@32:18 compiler.warn.potentially.ambiguous.overload@36:9 compiler.warn.potentially.ambiguous.overload@39:9
import java.util.function.Consumer;
import java.util.function.Function;

interface First {
    default void h(Consumer<String> c) {}
}

interface Second {
    default void h(Function<String, String> g) {}
}

class Box<T> {
    void k(Consumer<String> c) {}
    void k(T t) {}
}

class Host {
    Runnable fieldInit = () -> {
        class FieldLocal {
            void f(Consumer<String> c) {}
            void f(Function<String, String> g) {}
            //~^ J11009 local-class
        }
    };

    void m() {
        class Declared {
            void f(Consumer<String> c) {}
            void f(Function<String, String> g) {}
            //~^ J11009 local-class
        }

        class Inherited implements First, Second {}
        //~^ J11009 local-class

        class Substituted extends Box<Function<String, Integer>> {}
        //~^ J11009 local-class
    }
}
