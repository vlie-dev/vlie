//! tests: J08015 resource-not-autocloseable
//! verdict: javac 27.0.1.1 reject h=202d0d36ec6f8a5c compiler.err.prob.found.req(compiler.misc.try.not.applicable.to.type,-)@5:21
class Session {
    void run() {
        try (String token = "abc") {
//~^ J08015 resource-not-autocloseable
            System.out.println(token);
        }
    }
}
