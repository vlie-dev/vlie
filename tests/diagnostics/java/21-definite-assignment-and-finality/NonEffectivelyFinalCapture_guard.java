//! verdict: javac 27.0.1.1 reject h=eb5606b470445cff compiler.err.cant.ref.non.effectively.final.var(compiler.misc.guard,-)@7:45
class N {
    void guard(Object o) {
        int k = 0;
        k = 1;
        switch (o) {
            case String s when s.length() > k -> {}
//                                          ^ J21007 guard-reads-reassigned-local
            default -> {}
        }
    }
}
