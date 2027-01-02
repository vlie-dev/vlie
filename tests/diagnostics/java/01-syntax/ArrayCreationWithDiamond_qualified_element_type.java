//! verdict: javac 27.0.1.1 reject h=be1bbc6f12e4e961 compiler.err.generic.array.creation@6:20 compiler.err.cannot.create.array.with.diamond@6:43
class Outer<T> {
    class Inner<U> {}

    void f() {
        Object a = new Outer<String>.Inner<>[2];
//~^ J01080 qualified-diamond-array-creation
//                 ^ J09006
    }
}
