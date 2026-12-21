//! verdict: javac 25.0.5 reject h=46e02a5dba09a3ea compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@10:20
class R {
    int a(int n) {
        var x = n <= 0 ? 0 : b(n - 1);
        return x;
    }

    int b(int n) {
        var x = n <= 0 ? 0 : a(n - 1);
        String s = x;
//                 ^ J08001 local-initializer
        return n;
    }
}
