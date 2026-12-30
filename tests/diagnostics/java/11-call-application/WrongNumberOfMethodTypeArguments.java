//! verdict: javac 27.0.1.1 reject h=a1f0dd400e16e67e compiler.err.cant.apply.symbol.noargs(compiler.misc.wrong.number.type.args,kindname.method)@6:27
class Generic {
    static <T> T one(T value) { return value; }

    void use() {
        String s = Generic.<String, Integer>one("a");
//                 ^ J11007 two-type-arguments-for-one-parameter
    }
}
