//! tests: J09021 checked-assignments
//! expect: none
//! xlint: unchecked
//! verdict: javac 25.0.5 accept h=1e158b2800217c99
class Boxes {
    static class Box<T> {
        T value;
        int count;
    }

    @SuppressWarnings("rawtypes")
    void run() {
        Box<String> typed = new Box<>();
        typed.value = "x";
        Box box = new Box();
        box.count = 1;
    }
}
