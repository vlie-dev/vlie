//! verdict: javac 27.0.1.1 reject h=bf2402d9e43f5efc compiler.err.cant.apply.diamond.1(compiler.misc.diamond,-)@10:16
// A poly conditional's arms, `Integer` and `String`, infer `T` as their
// least upper bound, an intersection no program can write.
class AnonymousConditional {
    static class Box<T> {
        Box(T t) {}
    }

    void make(boolean flag) {
        new Box<>(flag ? 1 : "s") {};
        //~^ J10001 anonymous-poly-conditional-intersection
    }
}
