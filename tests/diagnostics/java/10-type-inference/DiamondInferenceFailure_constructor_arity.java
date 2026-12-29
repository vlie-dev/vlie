//! verdict: javac 27.0.1.1 reject h=1cb697a261cc3a1a compiler.err.cant.apply.diamond.1(compiler.misc.diamond,-)@12:22 compiler.err.cant.apply.diamond.1(compiler.misc.diamond,-)@14:26
class Boxes {
    static class Box<T> {
        Box(T value) {
        }
    }

    static class Empty<T> {
    }

    void make() {
        Box<?> box = new Box<>();
        //~^ J10001 constructor-arity
        Empty<?> empty = new Empty<>(1);
        //~^ J10001 constructor-arity
    }
}
