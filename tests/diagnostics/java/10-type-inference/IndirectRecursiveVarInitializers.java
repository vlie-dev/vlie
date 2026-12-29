//! varies: the recursion runs through a third method
//! verdict: javac 27.0.1.1 reject h=3ddfa9653be31990 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@16:20
class R {
    int a(int n) {
        var x = n <= 0 ? 0 : b(n - 1);
        return x;
    }

    int b(int n) {
        var x = n <= 0 ? 0 : c(n - 1);
        return x;
    }

    int c(int n) {
        var x = n <= 0 ? 0 : a(n - 1);
        String s = x;
//                 ^ J08001 local-initializer
        return n;
    }
}
