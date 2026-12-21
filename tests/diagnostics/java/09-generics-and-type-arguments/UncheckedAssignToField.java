//! tests: J09021 raw-receiver-field
//! xlint: unchecked
//! verdict: javac 25.0.5 accept h=97a7bc3fd5352dd5 compiler.warn.unchecked.assign.to.var@12:12
class Boxes {
    static class Box<T> {
        T value;
    }

    @SuppressWarnings("rawtypes")
    void run() {
        Box box = new Box();
        box.value = "x";
//~^ J09021 raw-receiver-field
    }
}
