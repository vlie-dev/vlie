//! tests: J08010 second-search-skips-an-open-array
//! verdict: javac 27.0.1.1 reject h=aeb0aef894fadac2 compiler.err.prob.found.req(compiler.misc.invalid.mref,-)@21:14
// An unbound reference's second search runs only when the function type's
// first parameter can be a subtype of the qualifier's class (JLS 15.13.1).
// An array is a subtype of `Object`, `Cloneable` and `Serializable` alone,
// so `T[]` rules the search out while `T` is still open, and `Foo::baz`
// finds no static `baz(T[])`.
import java.util.function.Function;

class Foo {
    String baz() {
        return "";
    }
}

class Use {
    static <T> void take(Function<T[], String> h) {
    }

    void use() {
        take(Foo::baz);
//~^ J08010 second-search-skips-an-open-array
    }
}
