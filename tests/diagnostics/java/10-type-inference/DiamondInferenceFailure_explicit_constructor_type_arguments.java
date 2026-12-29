//! tests: J10001 diamond-with-explicit-type-arguments
//! verdict: javac 27.0.1.1 reject h=5c9f4a5f02fca84b compiler.err.cant.apply.diamond.1(compiler.misc.diamond.and.explicit.params,-)@10:44
class Holder {
    static class Box<X> {
        <Z> Box() {
        }
    }

    void make() {
        Box<String> box = new <Integer> Box<>();
//~^ J10001 diamond-with-explicit-type-arguments
    }
}
