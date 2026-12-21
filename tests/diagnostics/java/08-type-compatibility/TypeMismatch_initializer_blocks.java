//! tests: J08001 in-static-initializer
//! tests: J08001 in-instance-initializer
//! verdict: javac 25.0.5 reject h=7d451c7a7e832bd4 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@9:17 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@14:17
class Settings {
    static int limit;
    int depth;

    static {
        limit = "ten";
//~^ J08001 in-static-initializer
    }

    {
        depth = "two";
//~^ J08001 in-instance-initializer
    }
}
