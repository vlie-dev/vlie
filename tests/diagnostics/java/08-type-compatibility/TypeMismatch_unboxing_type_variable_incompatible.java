//! verdict: javac 25.0.5 reject h=d041627ada5d8654 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@4:18
class A<T extends Number> {
    void m(T value) {
        long n = value;
//               ^^^^^ J08001 unboxing-type-variable-incompatible
    }
}
