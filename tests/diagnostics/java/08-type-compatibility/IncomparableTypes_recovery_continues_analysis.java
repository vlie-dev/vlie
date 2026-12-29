//! verdict: javac 27.0.1.1 reject h=1b979a9cea6e460f compiler.err.incomparable.types@4:24 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@6:21
class IncomparableTypesRecovery {
    void f(String s, Integer i) {
        boolean eq = s == i;
//                   ^ J08005 recovery-continues-analysis
        int after = "bad";
//                  ^ J08001
    }
}
