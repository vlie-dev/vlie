//! tests: J11009 inherited-partner
//! xlint: overloads
//! verdict: javac 27.0.1.1 accept h=ef8ba6c4bade1ba5 compiler.warn.potentially.ambiguous.overload@15:10 compiler.warn.potentially.ambiguous.overload@17:10 compiler.warn.potentially.ambiguous.overload@19:10 compiler.warn.potentially.ambiguous.overload@28:19 compiler.warn.potentially.ambiguous.overload@34:10 compiler.warn.potentially.ambiguous.overload@39:10 compiler.warn.potentially.ambiguous.overload@44:17
import java.util.function.Consumer;
import java.util.function.Function;
import java.util.function.Predicate;

class Base {
    void m(Consumer<String> c) {}
    static void s(Consumer<String> c) {}
    protected void p(Consumer<String> c) {}
}

class Child extends Base {
    void m(Function<String, Integer> f) {}
    //~^ J11009 inherited-partner
    void s(Function<String, Integer> f) {}
    //~^ J11009 inherited-partner
    void p(Function<String, Integer> f) {}
    //~^ J11009 inherited-partner
}

interface Port {
    void m(Consumer<String> c);
}

abstract class Implementor implements Port {
    abstract void m(Function<String, Integer> f);
    //~^ J11009 inherited-partner
}

class Pair {
    void m(Consumer<String> c) {}
    void m(Function<String, Integer> f) {}
    //~^ J11009 inherited-partner
}

class Adds extends Pair {
    void m(Predicate<String> p) {}
    //~^ J11009 inherited-partner
}

abstract class Items implements Iterable<String> {
    public void forEach(Function<String, Integer> f) {}
    //~^ J11009 inherited-partner
}
