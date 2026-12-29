//! verdict: javac 27.0.1.1 reject h=ea67e691c616c20b compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@20:20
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
        var x = n <= 0 ? 0 : new C().c(n - 1);
        return x;
    }
}
// ===== file: C.java =====
class C {
    int c(int n) {
        var x = n <= 0 ? 0 : new A().a(n - 1);
        String s = x;
//                 ^ J08001 local-initializer
        return n;
    }
}
