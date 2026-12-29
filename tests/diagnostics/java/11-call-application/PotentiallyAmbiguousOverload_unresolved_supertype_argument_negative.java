//! tests: J11009 unresolved-supertype-argument
//! xlint: overloads
//! verdict: javac 27.0.1.1 reject h=1d1d8ad061be4777 compiler.err.cant.resolve(-,kindname.class)@11:24
import java.util.function.Consumer;
import java.util.function.Function;

class Base<T extends Consumer<String>> {
    void f(T a) {}
}

class Sub extends Base<Missing> {
    //~^ J06007
    void f(Function<String, Integer> b) {}
}
