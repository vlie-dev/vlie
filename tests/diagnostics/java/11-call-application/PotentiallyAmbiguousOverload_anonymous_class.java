//! tests: J11009 anonymous-class
//! xlint: overloads
//! verdict: javac 27.0.1.1 accept h=1c3243d313a59334 compiler.warn.potentially.ambiguous.overload@15:14 compiler.warn.potentially.ambiguous.overload@22:18 compiler.warn.potentially.ambiguous.overload@26:81 compiler.warn.potentially.ambiguous.overload@34:14
import java.util.function.Consumer;
import java.util.function.Function;

class Box<T> {
    void m(Consumer<String> c) {}
    void m(T t) {}
}

class InMethodAndField {
    Object field = new Object() {
        void f(Consumer<String> c) {}
        void f(Function<String, String> g) {}
        //~^ J11009 anonymous-class
    };

    void m() {
        Object o = new Object() {
            void f(Consumer<String> c) {}
            void f(Function<String, String> g) {}
            //~^ J11009 anonymous-class
        };

        Box<Function<String, Integer>> b = new Box<Function<String, Integer>>() {};
        //~^ J11009 anonymous-class
    }
}

enum ConstantBody {
    A {
        void f(Consumer<String> c) {}
        void f(Function<String, String> g) {}
        //~^ J11009 anonymous-class
    };
}
