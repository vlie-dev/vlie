//! verdict: javac 27.0.1.1 reject h=20e1314515b7fdb2 compiler.err.bad.initializer@6:14 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@8:26
import java.util.List;

class BadForEachVariableRecovery {
    void f(List<String> names) {
        for (name : names) {
//           ^ J08029 recovery-continues-analysis
            int inside = "bad";
//                       ^ J08001
        }
    }
}
