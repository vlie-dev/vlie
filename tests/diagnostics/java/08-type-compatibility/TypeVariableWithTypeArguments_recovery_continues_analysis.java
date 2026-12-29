//! verdict: javac 27.0.1.1 reject h=dbe849ec0879ca29 compiler.err.type.found.req(compiler.misc.type.parameter,-)@5:10 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@7:17
import java.util.List;

class TypeVariableWithTypeArgumentsRecovery<T> {
    List<T<Integer>> field;
//       ^ J08031 recovery-continues-analysis
    int after = "bad";
//              ^ J08001
}
