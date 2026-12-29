//! tests: J08015 type-variable-or-primitive
//! verdict: javac 27.0.1.1 reject h=ead35ae389c14670 compiler.err.prob.found.req(compiler.misc.try.not.applicable.to.type,-)@10:16 compiler.err.prob.found.req(compiler.misc.try.not.applicable.to.type,-)@12:14 compiler.err.prob.found.req(compiler.misc.try.not.applicable.to.type,-)@15:38 compiler.err.prob.found.req(compiler.misc.try.not.applicable.to.type,-)@17:68 compiler.err.prob.found.req(compiler.misc.try.not.applicable.to.type,-)@19:70 compiler.err.prob.found.req(compiler.misc.try.not.applicable.to.type,-)@21:38 compiler.err.prob.found.req(compiler.misc.try.not.applicable.to.type,-)@23:38
// A resource's type is a subtype of AutoCloseable: no primitive or array
// type is, and a type variable is when one of its bounds is.
class Resources {
    static class Plain { public void close() {} }
    interface Closing { void close(); }

    <T extends Plain> void bounded(T t) {
        try (T x = t) {}
//             ^ J08015
        try (t) {}
//           ^ J08015
    }
    <T> void unbounded(T t) { try (T x = t) {} }
//                                   ^ J08015
    <T extends Plain & Closing> void ownCloseMethods(T t) { try (T x = t) {} }
//                                                                 ^ J08015
    <T extends Plain, U extends T> void throughAnother(U u) { try (U x = u) {} }
//                                                                   ^ J08015
    void primitive(int i) { try (int x = i) {} }
//                                   ^ J08015
    void array(int[] i) { try (int[] x = i) {} }
//                                   ^ J08015

    <T extends Plain & AutoCloseable> void closeable(T t) throws Exception { try (T x = t) {} }
    <T extends AutoCloseable, U extends T> void closeableThroughAnother(U u) throws Exception {
        try (u) {}
    }
}
