//! tests: J11001 raw-receiver-erases-generic-method
//! verdict: javac 27.0.1.1 reject h=28921ab4ef6a9cb4 compiler.err.cant.apply.symbol(compiler.misc.arg.length.mismatch,kindname.method)@11:12
// A generic method reached through a raw type is erased whole (JLS 4.8), so
// it infers nothing and its count mismatch is the plain one.
class Box<E> {
    <T> void put(T value) {
    }

    @SuppressWarnings("rawtypes")
    static void use(Box raw) {
        raw.put("a", "b");
//~^ J11001 raw-receiver-erases-generic-method
    }
}
