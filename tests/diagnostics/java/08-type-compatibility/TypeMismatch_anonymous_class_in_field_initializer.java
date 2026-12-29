//! tests: J08001 in-anonymous-class-of-field-initializer
//! verdict: javac 27.0.1.1 reject h=f80a0cfbeb106f88 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@6:25
class Registry {
    Object handler = new Object() {
        int size() {
            int count = "none";
//~^ J08001 in-anonymous-class-of-field-initializer
            return count;
        }
    };
}
