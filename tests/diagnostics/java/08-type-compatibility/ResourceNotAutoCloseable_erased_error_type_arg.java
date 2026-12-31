//! verdict: javac 27.0.1.1 reject h=8041ca8c0e512759 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@5:19 compiler.err.prob.found.req(compiler.misc.try.not.applicable.to.type,-)@6:14
class Custom<T> {}

class ResourceErasedErrorTypeArg {
    void f(Custom<Missing> c) { //~ J06007
        try (c) {} //~ J08015
    }
}
