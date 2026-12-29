//! tests: J10005 lambda-as-an-operand
//! tests: J10005 lambda-as-a-qualifier
//! tests: J10006 method-reference-as-an-operand
//! tests: J10006 method-reference-as-a-qualifier
//! verdict: javac 27.0.1.1 reject h=cdf923a628ba4346 compiler.err.unexpected.lambda@12:22 compiler.err.unexpected.lambda@14:10 compiler.err.unexpected.mref@16:23 compiler.err.unexpected.mref@18:21
class Pipeline {
    static int size() {
        return 1;
    }

    void build() {
        boolean a = (() -> {}) instanceof Runnable;
//~^ J10005 lambda-as-an-operand
        (() -> {}).run();
//~^ J10005 lambda-as-a-qualifier
        boolean b = !(Pipeline::size);
//~^ J10006 method-reference-as-an-operand
        Object c = (Pipeline::size).toString();
//~^ J10006 method-reference-as-a-qualifier
    }
}
