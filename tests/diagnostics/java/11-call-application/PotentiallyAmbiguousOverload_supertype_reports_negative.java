//! tests: J11009 supertype-reports-the-pair
//! expect: none
//! xlint: overloads
//! verdict: javac 27.0.1.1 accept h=7456739eee7f5bb0
import java.util.function.Consumer;
import java.util.function.Function;
import java.util.function.Predicate;

class Base {
    @SuppressWarnings("overloads")
    void m(Consumer<String> c) {}
    @SuppressWarnings("overloads")
    void m(Function<String, Integer> f) {}
    @SuppressWarnings("overloads")
    void m(Predicate<String> p) {}
}

class Inherits extends Base {}

class OverridesOne extends Base {
    void m(Consumer<String> c) {}
}

class OverridesBoth extends Base {
    void m(Consumer<String> c) {}
    void m(Function<String, Integer> f) {}
}

class OverridesThird extends Base {
    void m(Predicate<String> p) {}
}

@SuppressWarnings("overloads")
class Statics {
    static void n(Consumer<String> c) {}
    static void n(Function<String, Integer> f) {}
}

class Hides extends Statics {
    static void n(Consumer<String> c) {}
    static void n(Function<String, Integer> f) {}
}

@SuppressWarnings("overloads")
interface Joined {
    void m(Consumer<String> c);
    void m(Function<String, Integer> f);
}

abstract class ViaJoined implements Joined {}
