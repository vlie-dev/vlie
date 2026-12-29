//! expect: none
//! verdict: javac 27.0.1.1 accept h=932e9c1ef6ca9a29
class Probe {
    interface Builder<B extends Builder<B>> extends Cloneable {
        B clone();
        B model(String name);
        B combineWith(Builder<?> other);
    }

    static Builder<?> builder() {
        return null;
    }

    void check(Builder<?> param) {
        var defaults = builder().model("initial");
        defaults.clone().combineWith(builder());
        defaults.clone().model("changed");
        param.clone().model("direct");
    }
}
