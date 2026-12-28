//! verdict: javac 25.0.5 reject h=0feff572c357c4dc compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@4:18
class A<T extends Number> {
    void m(T value) {
        long n = value;
//               ^^^^^ J08001
    }
}
