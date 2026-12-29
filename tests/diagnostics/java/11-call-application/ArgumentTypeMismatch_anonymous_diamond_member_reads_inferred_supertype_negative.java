//! tests: J11003 anonymous-diamond-target-infers-supertype
//! expect: none
//! verdict: javac 27.0.1.1 accept h=47875e505c3339ad
// The diamond infers its supertype's arguments from the creation's argument
// and from its target, and the anonymous class's members, the creating
// body's later reads of the instance and a variable typed by it see them.
import java.util.ArrayList;
import java.util.List;

class Holder<T> {
    T value;
    Holder(T value) { this.value = value; }
    T get() { return value; }
    void set(T t) { value = t; }
}

class Use {
    void f() {
        Holder<String> fromArgument = new Holder<>("s") {
            private String upper() { return get().toUpperCase(); }
        };
        List<Integer> fromTarget = new ArrayList<>() {
            private boolean addOne() { return add(1); }
        };
        var local = new Holder<>(1) {
            private int twice() { return get() * 2; }
        };
        int n = local.twice() + local.get();
        local.set(n);
    }
}
