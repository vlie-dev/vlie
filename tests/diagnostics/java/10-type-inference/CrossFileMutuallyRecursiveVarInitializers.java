//! verdict: javac 27.0.1.1 reject h=0883ff1340dbdb30 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@13:20
// ===== file: A.java =====
class A {
    int a(int n) {
        var x = n <= 0 ? 0 : new B().b(n - 1);
        return x;
    }
}
// ===== file: B.java =====
class B {
    int b(int n) {
        var x = n <= 0 ? 0 : new A().a(n - 1);
        String s = x;
//                 ^ J08001 local-initializer
        return n;
    }
}
