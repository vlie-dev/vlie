//! verdict: javac 27.0.1.1 reject h=a1d655fa56b00206 compiler.err.cant.ref.non.effectively.final.var(compiler.misc.guard,-)@10:58
class GuardFrames {
    void check(Object selector, Object candidate) {
        int changed = 0;
        changed++;
        int bodyOnly = 0;
        bodyOnly++;
        switch (selector) {
            case String s when candidate instanceof String inner
                    && (inner = inner.trim()).length() > changed -> {
//                                                       ^ J21007 guard-reads-reassigned-local
                int copy = bodyOnly;
            }
            default -> {}
        }
    }
}
