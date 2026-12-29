//! tests: J08001 lambda-body-in-a-bare-call
//! verdict: javac 27.0.1.1 reject h=01ee4aa12c1c60ad compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@14:24 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@18:21
class Calls {
    interface Sink {
        void take(Integer value);
    }

    void accept(Sink sink) { }

    static void store(Sink sink) { }

    void run() {
        accept(x -> {
            String s = x;
//~^ J08001 lambda-body-in-a-bare-call
        });
        store(x -> {
            int n = "";
//~^ J08001 lambda-body-in-a-bare-call
        });
    }
}
